//! Layout fixtures: stacks, groups, containers, grids, papers, cards, dividers.

use rinch::prelude::*;

#[component]
pub(super) fn test_stack_layout() -> NodeHandle {
    rsx! {
        div { style: "padding: 16px; background: white;",
            Stack { gap: "sm",
                div { style: "background: #228be6; color: white; padding: 8px; height: 35px;", "Item 1" }
                div { style: "background: #40c057; color: white; padding: 8px; height: 35px;", "Item 2" }
                div { style: "background: #fab005; color: white; padding: 8px; height: 35px;", "Item 3" }
                div { style: "background: #fa5252; color: white; padding: 8px; height: 35px;", "Item 4" }
            }
        }
    }
}

#[component]
pub(super) fn test_stack_align() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "sm",
                Stack { gap: "xs", align: "flex-start",
                    div { style: "background: #228be6; color: white; padding: 4px 12px;", "Start" }
                }
                Stack { gap: "xs", align: "center",
                    div { style: "background: #40c057; color: white; padding: 4px 12px;", "Center" }
                }
                Stack { gap: "xs", align: "flex-end",
                    div { style: "background: #fab005; color: white; padding: 4px 12px;", "End" }
                }
                Stack { gap: "xs", align: "stretch",
                    div { style: "background: #fa5252; color: white; padding: 4px 12px;", "Stretch" }
                }
            }
        }
    }
}

#[component]
pub(super) fn test_group_layout() -> NodeHandle {
    rsx! {
        div { style: "padding: 16px; background: white;",
            Group { gap: "md",
                div { style: "background: #228be6; color: white; padding: 8px 16px; height: 35px;", "Left" }
                div { style: "background: #40c057; color: white; padding: 8px 16px; height: 35px;", "Center" }
                div { style: "background: #fab005; color: white; padding: 8px 16px; height: 35px;", "Right" }
            }
        }
    }
}

#[component]
pub(super) fn test_group_justify() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "sm",
                Group { justify: "flex-start",
                    Badge { "Start" } Badge { color: "green", "Items" }
                }
                Group { justify: "center",
                    Badge { "Center" } Badge { color: "green", "Items" }
                }
                Group { justify: "flex-end",
                    Badge { "End" } Badge { color: "green", "Items" }
                }
                Group { justify: "space-between",
                    Badge { "Between" } Badge { color: "green", "Items" }
                }
                Group { justify: "space-around",
                    Badge { "Around" } Badge { color: "green", "Items" }
                }
            }
        }
    }
}

#[component]
pub(super) fn test_center_component() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Center {
                Badge { size: "lg", "Centered Badge" }
            }
        }
    }
}

#[component]
pub(super) fn test_space_component() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "0",
                div { style: "background: #228be6; color: white; padding: 8px;", "Above xs" }
                Space { h: "xs" }
                div { style: "background: #40c057; color: white; padding: 8px;", "Above md" }
                Space { h: "md" }
                div { style: "background: #fab005; color: white; padding: 8px;", "Above xl" }
                Space { h: "xl" }
                div { style: "background: #fa5252; color: white; padding: 8px;", "Bottom" }
            }
        }
    }
}

#[component]
pub(super) fn test_container() -> NodeHandle {
    rsx! {
        div { style: "background: #f0f0f0;",
            Container { size: "sm",
                div { style: "background: #228be6; color: white; padding: 12px;", "Container sm" }
            }
        }
    }
}

#[component]
pub(super) fn test_simple_grid() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            SimpleGrid { cols: 3, spacing: "sm",
                div { style: "background: #228be6; color: white; padding: 12px; text-align: center;", "1" }
                div { style: "background: #40c057; color: white; padding: 12px; text-align: center;", "2" }
                div { style: "background: #fab005; color: white; padding: 12px; text-align: center;", "3" }
                div { style: "background: #fa5252; color: white; padding: 12px; text-align: center;", "4" }
                div { style: "background: #7950f2; color: white; padding: 12px; text-align: center;", "5" }
                div { style: "background: #e64980; color: white; padding: 12px; text-align: center;", "6" }
            }
        }
    }
}

#[component]
pub(super) fn test_paper_shadows() -> NodeHandle {
    rsx! {
        div { style: "padding: 16px; background: #f0f0f0;",
            Group { gap: "md",
                Paper { shadow: "xs", p: "md", Text { "Shadow xs" } }
                Paper { shadow: "sm", p: "md", Text { "Shadow sm" } }
                Paper { shadow: "md", p: "md", Text { "Shadow md" } }
                Paper { shadow: "lg", p: "md", Text { "Shadow lg" } }
                Paper { shadow: "xl", p: "md", Text { "Shadow xl" } }
            }
        }
    }
}

#[component]
pub(super) fn test_paper_radius() -> NodeHandle {
    rsx! {
        div { style: "padding: 16px; background: #f0f0f0;",
            Group { gap: "md",
                Paper { shadow: "sm", p: "md", radius: "xs", Text { "xs" } }
                Paper { shadow: "sm", p: "md", radius: "sm", Text { "sm" } }
                Paper { shadow: "sm", p: "md", radius: "md", Text { "md" } }
                Paper { shadow: "sm", p: "md", radius: "lg", Text { "lg" } }
                Paper { shadow: "sm", p: "md", radius: "xl", Text { "xl" } }
            }
        }
    }
}

#[component]
pub(super) fn test_paper_border() -> NodeHandle {
    rsx! {
        div { style: "padding: 16px; background: white;",
            Stack { gap: "md",
                Paper { p: "md", with_border: true, Text { "With border" } }
                Paper { p: "md", shadow: "sm", with_border: true, Text { "Border + shadow" } }
            }
        }
    }
}

#[component]
pub(super) fn test_card_basic() -> NodeHandle {
    rsx! {
        div { style: "padding: 16px; background: #f0f0f0;",
            Card { shadow: "sm", p: "lg", radius: "md",
                Text { weight: "600", "Card Title" }
                Text { size: "sm", color: "dimmed", "Card description with some content." }
            }
        }
    }
}

#[component]
pub(super) fn test_card_sections() -> NodeHandle {
    rsx! {
        div { style: "padding: 16px; background: #f0f0f0;",
            Card { shadow: "sm", p: "lg", radius: "md", with_border: true,
                CardSection { inherit_padding: true,
                    Text { weight: "600", "Section Header" }
                }
                Text { size: "sm", color: "dimmed", "Card body content between sections." }
                CardSection { inherit_padding: true,
                    Group { justify: "flex-end",
                        Button { variant: "subtle", "Cancel" }
                        Button { variant: "filled", "Submit" }
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn test_divider_variants() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "md",
                Text { "Above divider" }
                Divider {}
                Text { "Below divider" }
                Divider { label: "OR" }
                Text { "Below labeled divider" }
                Divider { size: "sm" }
                Text { "Thick divider above" }
            }
        }
    }
}

#[component]
pub(super) fn test_fieldset() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Fieldset { legend: "Personal Info",
                Stack { gap: "sm",
                    TextInput { label: "Name", placeholder: "Your name" }
                    TextInput { label: "Email", placeholder: "Your email" }
                }
            }
        }
    }
}
