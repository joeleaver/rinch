//! The pieces a `DropdownMenu` is built from: its target, its panel, and the
//! items, labels and dividers inside it.

use rinch_core::Component;
use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_tabler_icons::{TablerIcon, TablerIconStyle, render_tabler_icon};

use super::{close_menu_signal, find_menu_close_signal};

/// Target element for the dropdown menu.
#[derive(Debug, Default)]
pub struct DropdownMenuTarget;

impl Component for DropdownMenuTarget {
    fn render(&self, __scope: &mut RenderScope, children: &[NodeHandle]) -> NodeHandle {
        let target = rinch_macros::rsx! { div { class: "rinch-dropdown-menu__target" } };

        for child in children {
            target.append_child(child);
        }

        target
    }
}

/// Dropdown content container.
#[derive(Debug, Default)]
pub struct DropdownMenuDropdown;

impl Component for DropdownMenuDropdown {
    fn render(&self, __scope: &mut RenderScope, children: &[NodeHandle]) -> NodeHandle {
        let dropdown = rinch_macros::rsx! { div { class: "rinch-dropdown-menu__dropdown" } };
        dropdown.set_attribute("role", "menu");

        for child in children {
            dropdown.append_child(child);
        }

        dropdown
    }
}

/// A menu item in the dropdown.
#[derive(Debug, Default)]
pub struct DropdownMenuItem {
    /// Left section icon.
    pub left_section: Option<TablerIcon>,
    /// Right section icon.
    pub right_section: Option<TablerIcon>,
    /// Color variant.
    pub color: String,
    /// Whether item is disabled.
    pub disabled: bool,
    /// Click callback.
    pub onclick: Option<rinch_core::Callback>,
}

impl Component for DropdownMenuItem {
    fn render(&self, __scope: &mut RenderScope, children: &[NodeHandle]) -> NodeHandle {
        let mut classes = vec!["rinch-dropdown-menu__item"];

        if self.disabled {
            classes.push("rinch-dropdown-menu__item--disabled");
        }

        let color_style = if self.color.is_empty() {
            None
        } else {
            let c = &self.color;
            if c.starts_with('#') || c.starts_with("rgb") || c.starts_with("hsl") {
                Some(format!("--rinch-dropdown-menu-item-color: {}", c))
            } else {
                Some(format!(
                    "--rinch-dropdown-menu-item-color: var(--rinch-color-{}-6)",
                    c
                ))
            }
        };

        let btn = rinch_macros::rsx! { button { class: "rinch-dropdown-menu__item" } };
        btn.set_attribute("class", &classes.join(" "));
        btn.set_attribute("role", "menuitem");

        if let Some(ref style) = color_style {
            btn.set_attribute("style", style);
        }

        if self.disabled {
            btn.set_attribute("disabled", "");
        }

        // Click handler — also closes the parent menu if one exists.
        //
        // The lookup is `find_menu_close_signal(&btn_for_close)`, run at click
        // time rather than resolved once here at render time (issue #714), and
        // before the item's own callback, which may detach the button. An item
        // built inside a reactive block nested in the dropdown renders again on
        // every change to that block's own condition, long after the
        // container's own render — and a lookup
        // resolved at render time would see the container's render as already
        // finished. Walking the DOM from the clicked button instead finds the
        // menu's content root — which carries `MENU_CLOSE_ID_ATTR` for the
        // menu's whole lifetime — however late `btn` itself was built.
        //
        // A freed signal (the callback above disposed the scope that owns it
        // — an item whose action removes the very row the menu hangs off) is a
        // no-op inside `close_menu_signal`, same as it was here: there is
        // nothing left to close.
        if let Some(ref cb) = self.onclick {
            let btn_for_close = btn.clone();
            let handler_id = __scope.register_handler({
                let cb = cb.clone();
                move || {
                    let close = find_menu_close_signal(&btn_for_close);
                    cb.invoke();
                    close_menu_signal(close);
                }
            });
            btn.set_attribute("data-rid", &handler_id.0.to_string());
        }

        // Left section
        if let Some(icon) = self.left_section {
            let left_span = rinch_macros::rsx! { span { class: "rinch-dropdown-menu__item-left" } };
            let icon_el = render_tabler_icon(__scope, icon, TablerIconStyle::Outline);
            left_span.append_child(&icon_el);
            btn.append_child(&left_span);
        }

        // Label
        let label_span = rinch_macros::rsx! { span { class: "rinch-dropdown-menu__item-label" } };
        for child in children {
            label_span.append_child(child);
        }
        btn.append_child(&label_span);

        // Right section
        if let Some(icon) = self.right_section {
            let right_span =
                rinch_macros::rsx! { span { class: "rinch-dropdown-menu__item-right" } };
            let icon_el = render_tabler_icon(__scope, icon, TablerIconStyle::Outline);
            right_span.append_child(&icon_el);
            btn.append_child(&right_span);
        }

        btn
    }
}

/// A label/header in the dropdown.
#[derive(Debug, Default)]
pub struct DropdownMenuLabel;

impl Component for DropdownMenuLabel {
    fn render(&self, __scope: &mut RenderScope, children: &[NodeHandle]) -> NodeHandle {
        let label = rinch_macros::rsx! { div { class: "rinch-dropdown-menu__label" } };

        for child in children {
            label.append_child(child);
        }

        label
    }
}

/// A divider in the dropdown.
#[derive(Debug, Default)]
pub struct DropdownMenuDivider;

impl Component for DropdownMenuDivider {
    fn render(&self, __scope: &mut RenderScope, _children: &[NodeHandle]) -> NodeHandle {
        rinch_macros::rsx! { div { class: "rinch-dropdown-menu__divider" } }
    }
}
