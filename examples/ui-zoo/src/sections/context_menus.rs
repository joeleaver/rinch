//! Context Menu section - rich interactive context menus demo.

use rinch::prelude::*;

#[component]
pub fn context_menus_section() -> NodeHandle {
    let last_action = Signal::new(String::new());
    let bold = Signal::new(false);
    let italic = Signal::new(false);
    let underline = Signal::new(false);
    let font_size = Signal::new(14.0);
    let opacity = Signal::new(100.0);

    rsx! {
        Fragment {
            Stack { gap: "xs",
                Title { order: 1, "Context Menu" }
                Text { size: "lg", color: "dimmed",
                    "Rich, interactive context menus with arbitrary components — not just text labels."
                }
            }
            Space { h: "xl" }

            // Last action display
            Paper { p: "md", radius: "md", with_border: true,
                Group { gap: "sm",
                    Text { weight: "600", "Last action:" }
                    Text { color: "dimmed", {|| {
                        let v = last_action.get();
                        if v.is_empty() { "None".to_string() } else { v }
                    }} }
                }
            }
            Space { h: "lg" }

            // --- Rich Context Menu Demo ---
            Title { order: 3, "Rich Context Menu" }
            Text { size: "sm", color: "dimmed",
                "Right-click the text below to get a formatting menu with live controls."
            }
            Space { h: "sm" }

            ContextMenu {
                ContextMenuTarget {
                    Paper { p: "lg", radius: "md", with_border: true, style: "cursor: context-menu; min-height: 80px;",
                        p {
                            style: {|| {
                                let mut s = format!("font-size: {}px; opacity: {};",
                                    font_size.get(),
                                    opacity.get() / 100.0);
                                if bold.get() { s.push_str(" font-weight: bold;"); }
                                if italic.get() { s.push_str(" font-style: italic;"); }
                                if underline.get() { s.push_str(" text-decoration: underline;"); }
                                s
                            }},
                            "Right-click me to format this text. The context menu contains checkboxes, a slider, and action buttons — things native OS menus can't do."
                        }
                    }
                }
                ContextMenuDropdown {
                    // Checkboxes for text formatting
                    div { style: "padding: 6px 8px;",
                        Checkbox {
                            label: "Bold",
                            checked_fn: move || bold.get(),
                            onchange: move || bold.update(|v| *v = !*v)
                        }
                    }
                    div { style: "padding: 6px 8px;",
                        Checkbox {
                            label: "Italic",
                            checked_fn: move || italic.get(),
                            onchange: move || italic.update(|v| *v = !*v)
                        }
                    }
                    div { style: "padding: 6px 8px;",
                        Checkbox {
                            label: "Underline",
                            checked_fn: move || underline.get(),
                            onchange: move || underline.update(|v| *v = !*v)
                        }
                    }

                    DropdownMenuDivider {}

                    // Font size slider
                    div { style: "padding: 8px 12px;",
                        Text { size: "xs", color: "dimmed", "Font Size" }
                        Space { h: "xs" }
                        Slider {
                            min: 8.0,
                            max: 32.0,
                            step: 1.0,
                            value_signal: Some(font_size),
                            onchange: move |v: f64| font_size.set(v),
                            size: "sm"
                        }
                    }

                    // Opacity slider
                    div { style: "padding: 8px 12px;",
                        Text { size: "xs", color: "dimmed", "Opacity" }
                        Space { h: "xs" }
                        Slider {
                            min: 10.0,
                            max: 100.0,
                            step: 5.0,
                            value_signal: Some(opacity),
                            onchange: move |v: f64| opacity.set(v),
                            size: "sm"
                        }
                    }

                    DropdownMenuDivider {}

                    // Regular menu items
                    DropdownMenuItem {
                        onclick: {
                            let la = last_action;
                            move || {
                                bold.set(false);
                                italic.set(false);
                                underline.set(false);
                                font_size.set(14.0);
                                opacity.set(100.0);
                                la.set("Reset formatting".into());
                            }
                        },
                        "Reset All"
                    }
                }
            }

            Space { h: "xl" }

            // --- Simple Context Menu ---
            Title { order: 3, "Simple Context Menu" }
            Text { size: "sm", color: "dimmed",
                "A basic context menu with action items and cascading submenus (hover, click or ArrowRight to open). Right-click the targets below."
            }
            Space { h: "sm" }

            Group { gap: "md",
                {corner_target(__scope, last_action, "Target A")}
                {corner_target(__scope, last_action, "Target B")}
            }

            Space { h: "xl" }
            {options_demo(__scope, last_action)}
        }
    }
}

/// #2170: the options, and one menu shared by many rows through a handle.
fn options_demo(__scope: &mut RenderScope, last_action: Signal<String>) -> NodeHandle {
    let disabled = Signal::new(false);
    let reopen = Signal::new(true);
    let menu_key = Signal::new(true);
    let allow = Signal::new(true);
    let opens = Signal::new(0u32);
    let shared = ContextMenuHandle::new();
    let rows: Vec<u32> = (1..=5).collect();

    rsx! {
        Fragment {
            Title { order: 3, "Options" }
            Text { size: "sm", color: "dimmed",
                "Right-click the target, or focus it (Tab) and press the menu key or Shift+F10: the first item is selected. Right-click elsewhere while it is open to re-open it there. Escape closes it."
            }
            Space { h: "sm" }
            Group { gap: "lg",
                Switch { label: "disabled", checked_fn: move || disabled.get(),
                    onchange: move || disabled.update(|v| *v = !*v) }
                Switch { label: "reopen_on_context_click", checked_fn: move || reopen.get(),
                    onchange: move || reopen.update(|v| *v = !*v) }
                Switch { label: "open_on_menu_key", checked_fn: move || menu_key.get(),
                    onchange: move || menu_key.update(|v| *v = !*v) }
                Switch { label: "on_open allows", checked_fn: move || allow.get(),
                    onchange: move || allow.update(|v| *v = !*v) }
            }
            Space { h: "sm" }
            ContextMenu {
                disabled: {|| disabled.get()},
                reopen_on_context_click: {|| reopen.get()},
                open_on_menu_key: {|| menu_key.get()},
                min_width: 240.0f32,
                collision_padding: 16.0f32,
                z_index: 450i32,
                on_open: move |x: f32, y: f32| {
                    opens.update(|n| *n += 1);
                    last_action.set(format!("on_open at ({x:.0}, {y:.0})"));
                    allow.get()
                },
                on_close: move || last_action.set("on_close".into()),
                ContextMenuTarget {
                    div {
                        class: "zoo-context-options-target",
                        tabindex: "0",
                        style: "padding: 24px 32px; background: var(--rinch-color-default-hover); border-radius: var(--rinch-radius-default); cursor: context-menu;",
                        Text { color: "dimmed", size: "sm",
                            {|| format!("Options target (opened {} times, min_width 240, collision_padding 16)", opens.get())}
                        }
                    }
                }
                ContextMenuDropdown {
                    DropdownMenuItem { onclick: move || last_action.set("Cut".into()), "Cut" }
                    DropdownMenuItem { onclick: move || last_action.set("Copy".into()), "Copy" }
                    DropdownMenuItem { onclick: move || last_action.set("Paste".into()), "Paste" }
                }
            }

            Space { h: "lg" }
            Title { order: 4, "One menu, many rows" }
            Text { size: "sm", color: "dimmed",
                "A single ContextMenu with no target, opened at the pointer from each row's oncontextmenu through a ContextMenuHandle."
            }
            Space { h: "sm" }
            ContextMenu { handle: shared.clone(),
                ContextMenuDropdown {
                    DropdownMenuItem { onclick: move || last_action.set("Rename row".into()), "Rename" }
                    DropdownMenuItem { onclick: move || last_action.set("Delete row".into()), color: "red", "Delete" }
                }
            }
            Stack { gap: "xs",
                for row in rows.clone() {
                    div {
                        key: row,
                        class: "zoo-context-row",
                        style: "padding: 8px 12px; border: 1px solid var(--rinch-color-default-border); border-radius: var(--rinch-radius-default); cursor: context-menu;",
                        oncontextmenu: {
                            let shared = shared.clone();
                            move || {
                                let ctx = get_click_context();
                                shared.open_at(ctx.mouse_x, ctx.mouse_y);
                                last_action.set(format!("Row {row}"));
                            }
                        },
                        {format!("Row {row}")}
                    }
                }
            }
        }
    }
}

fn corner_target(
    __scope: &mut RenderScope,
    last_action: Signal<String>,
    label: &str,
) -> NodeHandle {
    let label_owned = label.to_string();
    rsx! {
        ContextMenu {
            ContextMenuTarget {
                div {
                    style: "padding: 24px 32px; background: var(--rinch-color-default-hover); border-radius: var(--rinch-radius-default); cursor: context-menu;",
                    Text { color: "dimmed", size: "sm", {label_owned.clone()} }
                }
            }
            ContextMenuDropdown {
                DropdownMenuItem {
                    onclick: { let l = label_owned.clone(); move || last_action.set(format!("Edit ({})", l)) },
                    "Edit"
                }
                DropdownMenuItem {
                    onclick: { let l = label_owned.clone(); move || last_action.set(format!("Duplicate ({})", l)) },
                    "Duplicate"
                }
                DropdownMenuSub { label: "Move to",
                    DropdownMenuItem {
                        onclick: { let l = label_owned.clone(); move || last_action.set(format!("Move to Inbox ({})", l)) },
                        "Inbox"
                    }
                    DropdownMenuSub { label: "Archive",
                        DropdownMenuItem {
                            onclick: { let l = label_owned.clone(); move || last_action.set(format!("Archive 2025 ({})", l)) },
                            "2025"
                        }
                        DropdownMenuItem {
                            onclick: { let l = label_owned.clone(); move || last_action.set(format!("Archive 2026 ({})", l)) },
                            "2026"
                        }
                    }
                }
                DropdownMenuSub { label: "Locked", disabled: true,
                    DropdownMenuItem { "Never shown" }
                }
                DropdownMenuDivider {}
                DropdownMenuItem {
                    color: "red",
                    onclick: { let l = label_owned.clone(); move || last_action.set(format!("Delete ({})", l)) },
                    "Delete"
                }
            }
        }
    }
}
