//! Overlays section - Modal, Drawer, Popover, Tooltip, etc.

use rinch::prelude::*;

/// State for the Overlays section, stored in a store.
#[derive(Clone)]
pub struct OverlaysSectionState {
    pub modal_opened: Signal<bool>,
    pub modal_lg_opened: Signal<bool>,
    pub drawer_opened: Signal<bool>,
    pub drawer_right_opened: Signal<bool>,
    pub dropdown_opened: Signal<bool>,
    pub notification_visible: Signal<bool>,
    pub dropdown_selection: Signal<String>,
    pub popover_opened: Signal<bool>,
    pub popover_range: Signal<String>,
    pub popover_title: Signal<String>,
    pub outside_clicks: Signal<u32>,
}

/// Initialize the Overlays section state. Call this from the main app function.
pub fn init_overlays_state() {
    create_store(OverlaysSectionState {
        modal_opened: Signal::new(false),
        modal_lg_opened: Signal::new(false),
        drawer_opened: Signal::new(false),
        drawer_right_opened: Signal::new(false),
        dropdown_opened: Signal::new(false),
        notification_visible: Signal::new(false),
        dropdown_selection: Signal::new("None".to_string()),
        popover_opened: Signal::new(false),
        popover_range: Signal::new("7d".to_string()),
        popover_title: Signal::new("CPU".to_string()),
        outside_clicks: Signal::new(0),
    });
}

#[component]
pub fn overlays_section() -> NodeHandle {
    let state = use_store::<OverlaysSectionState>();

    let (
        modal_opened,
        modal_lg_opened,
        drawer_opened,
        drawer_right_opened,
        dropdown_opened,
        notification_visible,
        dropdown_selection,
        popover_opened,
        popover_range,
        popover_title,
        outside_clicks,
    ) = (
        state.modal_opened,
        state.modal_lg_opened,
        state.drawer_opened,
        state.drawer_right_opened,
        state.dropdown_opened,
        state.notification_visible,
        state.dropdown_selection,
        state.popover_opened,
        state.popover_range,
        state.popover_title,
        state.outside_clicks,
    );

    rsx! {
        Fragment {
            // ============================================
            // PAGE CONTENT
            // ============================================
            Stack { gap: "xs",
                Title { order: 1, "Overlays" }
                Text { size: "lg", color: "dimmed",
                    "Components that appear above other content"
                }
            }
            Space { h: "xl" }

            // ============================================
            // MODAL
            // ============================================
            Title { order: 3, "Modal" }
            Space { h: "sm" }
            Text { color: "dimmed", size: "sm", "Centered dialogs for focused user interactions." }
            Space { h: "md" }

            SimpleGrid { cols: Some(2), spacing: "lg",
                // Basic modal
                Paper { p: "xl", radius: "md", with_border: true,
                    Stack { gap: "md",
                        Text { weight: "600", "Basic Modal" }
                        Text { size: "sm", color: "dimmed", "Click to open a modal dialog." }
                        Divider {}
                        Button { onclick: move || modal_opened.set(true), "Open Modal" }
                    }
                }

                // Large modal
                Paper { p: "xl", radius: "md", with_border: true,
                    Stack { gap: "md",
                        Text { weight: "600", "Large Modal" }
                        Text { size: "sm", color: "dimmed", "Modals support xs, sm, md, lg, xl, and full sizes." }
                        Divider {}
                        Button { variant: "outline", onclick: move || modal_lg_opened.set(true), "Open Large Modal" }
                    }
                }
            }

            Space { h: "xl" }

            // ============================================
            // DRAWER
            // ============================================
            Title { order: 3, "Drawer" }
            Space { h: "sm" }
            Text { color: "dimmed", size: "sm", "Slide-out panels from screen edges." }
            Space { h: "md" }

            SimpleGrid { cols: Some(2), spacing: "lg",
                // Drawers
                Paper { p: "xl", radius: "md", with_border: true,
                    Stack { gap: "md",
                        Text { weight: "600", "Position Variants" }
                        Text { size: "sm", color: "dimmed", "Drawers can slide in from any edge." }
                        Divider {}
                        Group { gap: "sm",
                            Button { onclick: move || drawer_opened.set(true), "Left Drawer" }
                            Button { variant: "outline", onclick: move || drawer_right_opened.set(true), "Right Drawer" }
                        }
                        Space { h: "sm" }
                        Group { gap: "xs",
                            Badge { color: "blue", variant: "light", "left" }
                            Badge { color: "cyan", variant: "light", "right" }
                            Badge { color: "teal", variant: "light", "top" }
                            Badge { color: "green", variant: "light", "bottom" }
                        }
                    }
                }

                // Drawer info
                Paper { p: "xl", radius: "md", with_border: true,
                    Stack { gap: "md",
                        Text { weight: "600", "Drawer Sizes" }
                        Text { size: "sm", color: "dimmed", "Control drawer width/height with size prop." }
                        Divider {}
                        Stack { gap: "xs",
                            Group { gap: "sm",
                                Badge { "xs" }
                                Text { size: "xs", color: "dimmed", "280px" }
                            }
                            Group { gap: "sm",
                                Badge { "sm" }
                                Text { size: "xs", color: "dimmed", "320px" }
                            }
                            Group { gap: "sm",
                                Badge { "md" }
                                Text { size: "xs", color: "dimmed", "380px (default)" }
                            }
                            Group { gap: "sm",
                                Badge { "lg" }
                                Text { size: "xs", color: "dimmed", "500px" }
                            }
                            Group { gap: "sm",
                                Badge { "xl" }
                                Text { size: "xs", color: "dimmed", "680px" }
                            }
                            Group { gap: "sm",
                                Badge { "full" }
                                Text { size: "xs", color: "dimmed", "100%" }
                            }
                        }
                    }
                }
            }

            Space { h: "xl" }

            // ============================================
            // DROPDOWN & TOOLTIP
            // ============================================
            Title { order: 3, "Dropdown & Tooltip" }
            Space { h: "sm" }
            Text { color: "dimmed", size: "sm", "Contextual menus and hover hints." }
            Space { h: "md" }

            SimpleGrid { cols: Some(2), spacing: "lg",
                // Dropdown
                Paper { p: "xl", radius: "md", with_border: true,
                    Stack { gap: "md",
                        Group { justify: "between",
                            Text { weight: "600", "Dropdown Menu" }
                            Badge { color: "violet", variant: "light", {|| dropdown_selection.get()} }
                        }
                        Text { size: "sm", color: "dimmed", "Click to open a menu of actions." }
                        Divider {}
                        DropdownMenu {
                            opened_fn: move || dropdown_opened.get(),
                            on_close: move || dropdown_opened.set(false),
                            DropdownMenuTarget {
                                Button { onclick: move || dropdown_opened.update(|v| *v = !*v), "Open Menu" }
                            }
                            DropdownMenuDropdown {
                                DropdownMenuItem {
                                    onclick: move || dropdown_selection.set("Edit".to_string()),
                                    "Edit"
                                }
                                DropdownMenuItem {
                                    onclick: move || dropdown_selection.set("Duplicate".to_string()),
                                    "Duplicate"
                                }
                                DropdownMenuSub { label: "Share", left_section: rinch_tabler_icons::TablerIcon::Share,
                                    DropdownMenuItem {
                                        onclick: move || dropdown_selection.set("Copy link".to_string()),
                                        "Copy link"
                                    }
                                    DropdownMenuSub { label: "Send to",
                                        DropdownMenuItem {
                                            onclick: move || dropdown_selection.set("Send: email".to_string()),
                                            "Email"
                                        }
                                        DropdownMenuItem {
                                            onclick: move || dropdown_selection.set("Send: chat".to_string()),
                                            "Chat"
                                        }
                                    }
                                }
                                DropdownMenuDivider {}
                                DropdownMenuItem {
                                    color: "red",
                                    onclick: move || dropdown_selection.set("Delete".to_string()),
                                    "Delete"
                                }
                            }
                        }
                    }
                }

                // Tooltip
                Paper { p: "xl", radius: "md", with_border: true,
                    Stack { gap: "md",
                        Text { weight: "600", "Tooltip" }
                        Text { size: "sm", color: "dimmed", "Brief hints that appear on hover." }
                        Divider {}
                        Group { gap: "md",
                            Tooltip { label: "This is a tooltip",
                                Button { variant: "outline", "Hover me" }
                            }
                            Tooltip { label: "Right position", position: "right",
                                Button { variant: "light", "Or me" }
                            }
                            Tooltip { label: "Bottom tooltip", position: "bottom",
                                Badge { size: "lg", "Badge" }
                            }
                        }
                    }
                }
            }

            Space { h: "xl" }

            // ============================================
            // POPOVER
            // ============================================
            Title { order: 3, "Popover" }
            Space { h: "sm" }
            Text { color: "dimmed", size: "sm", "Settings beside a widget: a Select inside a popover, autofocus on open, focus back on close." }
            Space { h: "md" }

            Paper { p: "xl", radius: "md", with_border: true,
                Group { gap: "md",
                    Popover {
                        opened_fn: move || popover_opened.get(),
                        onclose: move || popover_opened.set(false),
                        position: "bottom-start",
                        width: "280px",
                        PopoverTarget {
                            Button { onclick: move || popover_opened.update(|v| *v = !*v), "Widget settings" }
                        }
                        PopoverDropdown {
                            Stack { gap: "sm",
                                TextInput {
                                    label: "Title",
                                    autofocus: true,
                                    value_fn: move || popover_title.get(),
                                    oninput: move |v: String| popover_title.set(v),
                                }
                                Select {
                                    label: "Range",
                                    data: vec![
                                        SelectOption::new("1h", "Past hour"),
                                        SelectOption::new("24h", "Past day"),
                                        SelectOption::new("7d", "Past week"),
                                        SelectOption::new("30d", "Past month"),
                                    ],
                                    value_fn: move || popover_range.get(),
                                    onchange: move |v: String| popover_range.set(v),
                                }
                            }
                        }
                    }
                    Button { variant: "outline", onclick: move || outside_clicks.update(|n| *n += 1), "Outside button" }
                    Text { size: "sm", color: "dimmed",
                        {|| format!("{} · {} · outside clicks: {}", popover_title.get(), popover_range.get(), outside_clicks.get())}
                    }
                }
            }

            Space { h: "xl" }

            // ============================================
            // NOTIFICATION
            // ============================================
            Title { order: 3, "Notification" }
            Space { h: "sm" }
            Text { color: "dimmed", size: "sm", "Toast-style messages for temporary feedback." }
            Space { h: "md" }

            Paper { p: "xl", radius: "md", with_border: true,
                Stack { gap: "md",
                    Text { weight: "600", "Interactive Notification" }
                    Text { size: "sm", color: "dimmed", "Notifications appear as floating toasts." }
                    Divider {}
                    Button { color: "green", onclick: move || notification_visible.set(true), "Show Notification" }
                }
            }

            // Note: Actual Modal, Drawer, and Notification overlay components are rendered
            // at the body level in main.rs for proper fixed positioning over the entire window.
        }
    }
}
