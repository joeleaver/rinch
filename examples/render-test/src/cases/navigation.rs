//! Navigation fixtures: breadcrumbs, tabs, nav links, pagination, steppers, accordions.

use rinch::prelude::*;

#[component]
pub(super) fn test_tabs_default() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Tabs { default_value: "gallery",
                TabsList {
                    Tab { value: "gallery", "Gallery" }
                    Tab { value: "messages", "Messages" }
                    Tab { value: "settings", "Settings" }
                }
                TabsPanel { value: "gallery",
                    Text { size: "sm", "Gallery tab content" }
                }
            }
        }
    }
}

#[component]
pub(super) fn test_tabs_pills() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Tabs { default_value: "first", variant: "pills",
                TabsList {
                    Tab { value: "first", "First" }
                    Tab { value: "second", "Second" }
                    Tab { value: "third", "Third" }
                }
                TabsPanel { value: "first",
                    Text { size: "sm", "First tab content" }
                }
            }
        }
    }
}

#[component]
pub(super) fn test_navlink_basic() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "0",
                NavLink { label: "Home", active: true }
                NavLink { label: "Dashboard" }
                NavLink { label: "Settings" }
                NavLink { label: "Profile" }
            }
        }
    }
}

#[component]
pub(super) fn test_navlink_colors() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "0",
                NavLink { label: "Blue", active: true, color: "blue" }
                NavLink { label: "Green", active: true, color: "green" }
                NavLink { label: "Red", active: true, color: "red" }
                NavLink { label: "Violet", active: true, color: "violet" }
            }
        }
    }
}

#[component]
pub(super) fn test_pagination_basic() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Pagination { total: { 10u32 }, value: { 3u32 }, siblings: { 1u32 } }
        }
    }
}

#[component]
pub(super) fn test_stepper_basic() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stepper { active: { 1u32 },
                StepperStep { label: "Account", description: "Create account" }
                StepperStep { label: "Verify", description: "Verify email" }
                StepperStep { label: "Complete", description: "All done" }
            }
        }
    }
}

#[component]
pub(super) fn test_accordion_basic() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Accordion { default_value: "item-1",
                AccordionItem { value: "item-1",
                    AccordionControl { "First Section" }
                    AccordionPanel { Text { size: "sm", "Content of the first section." } }
                }
                AccordionItem { value: "item-2",
                    AccordionControl { "Second Section" }
                    AccordionPanel { Text { size: "sm", "Content of the second section." } }
                }
                AccordionItem { value: "item-3",
                    AccordionControl { "Third Section" }
                    AccordionPanel { Text { size: "sm", "Content of the third section." } }
                }
            }
        }
    }
}
