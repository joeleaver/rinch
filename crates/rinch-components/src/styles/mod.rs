//! Component CSS styles.
//!
//! Generates CSS classes for all components that integrate with the theme.
//! Each component has its own style module for maintainability.

use rinch_core::ComponentSheet;

mod accordion;
mod action_icon;
mod alert;
mod anchor;
mod app_menu_bar;
mod avatar;
mod badge;
mod blockquote;
mod borderless_window;
mod breadcrumbs;
mod button;
mod card;
mod center;
mod checkbox;
mod close_button;
mod code;
mod color_picker;
mod container;
mod context_menu;
mod divider;
mod drawer;
mod dropdown_menu;
mod fieldset;
mod floating_panel;
mod group;
mod highlight;
mod hover_card;
mod image;
mod kbd;
mod list;
mod loader;
mod loading_overlay;
mod mark;
mod modal;
mod navlink;
mod notification;
mod number_input;
mod pagination;
mod paper;
mod password_input;
mod popover;
mod progress;
mod radio;
mod select;
mod simple_grid;
mod skeleton;
mod slider;
mod sortable;
mod space;
mod stack;
mod stepper;
mod switch;
mod tabs;
mod text;
mod text_input;
mod textarea;
mod title;
mod tooltip;
mod tree;

/// Every component sheet, in cascade order (#3315): the order the sheets
/// always joined the theme in. A document installs each one the first time an
/// element carries one of its trigger classes, in this order's place, so which
/// sheets are installed never changes the order of any two rules.
pub static CATALOG: [ComponentSheet; 59] = [
    sheet("button", button::styles, button::TRIGGERS, false),
    sheet(
        "text_input",
        text_input::styles,
        text_input::TRIGGERS,
        false,
    ),
    sheet("text", text::styles, text::TRIGGERS, false),
    sheet("paper", paper::styles, paper::TRIGGERS, false),
    sheet("stack", stack::styles, stack::TRIGGERS, false),
    sheet("group", group::styles, group::TRIGGERS, false),
    sheet(
        "simple_grid",
        simple_grid::styles,
        simple_grid::TRIGGERS,
        false,
    ),
    sheet("badge", badge::styles, badge::TRIGGERS, false),
    sheet("divider", divider::styles, divider::TRIGGERS, false),
    sheet("container", container::styles, container::TRIGGERS, false),
    sheet("center", center::styles, center::TRIGGERS, false),
    sheet("space", space::styles, space::TRIGGERS, false),
    sheet("title", title::styles, title::TRIGGERS, false),
    sheet("anchor", anchor::styles, anchor::TRIGGERS, false),
    sheet("code", code::styles, code::TRIGGERS, false),
    sheet("kbd", kbd::styles, kbd::TRIGGERS, false),
    sheet("textarea", textarea::styles, textarea::TRIGGERS, false),
    sheet("checkbox", checkbox::styles, checkbox::TRIGGERS, false),
    sheet("switch", switch::styles, switch::TRIGGERS, false),
    sheet("select", select::styles, select::TRIGGERS, false),
    sheet("fieldset", fieldset::styles, fieldset::TRIGGERS, false),
    sheet("alert", alert::styles, alert::TRIGGERS, false),
    sheet("loader", loader::styles, loader::TRIGGERS, false),
    sheet("progress", progress::styles, progress::TRIGGERS, false),
    sheet(
        "action_icon",
        action_icon::styles,
        action_icon::TRIGGERS,
        false,
    ),
    sheet(
        "close_button",
        close_button::styles,
        close_button::TRIGGERS,
        false,
    ),
    sheet("radio", radio::styles, radio::TRIGGERS, false),
    sheet(
        "number_input",
        number_input::styles,
        number_input::TRIGGERS,
        false,
    ),
    sheet(
        "password_input",
        password_input::styles,
        password_input::TRIGGERS,
        false,
    ),
    sheet("avatar", avatar::styles, avatar::TRIGGERS, false),
    sheet("card", card::styles, card::TRIGGERS, false),
    sheet("tooltip", tooltip::styles, tooltip::TRIGGERS, false),
    sheet("skeleton", skeleton::styles, skeleton::TRIGGERS, false),
    sheet("image", image::styles, image::TRIGGERS, false),
    sheet("list", list::styles, list::TRIGGERS, false),
    sheet("slider", slider::styles, slider::TRIGGERS, false),
    sheet(
        "color_picker",
        color_picker::styles,
        color_picker::TRIGGERS,
        false,
    ),
    sheet(
        "blockquote",
        blockquote::styles,
        blockquote::TRIGGERS,
        false,
    ),
    sheet("mark", mark::styles, mark::TRIGGERS, false),
    sheet("highlight", highlight::styles, highlight::TRIGGERS, false),
    sheet("tabs", tabs::styles, tabs::TRIGGERS, false),
    sheet("accordion", accordion::styles, accordion::TRIGGERS, false),
    sheet(
        "breadcrumbs",
        breadcrumbs::styles,
        breadcrumbs::TRIGGERS,
        false,
    ),
    sheet(
        "pagination",
        pagination::styles,
        pagination::TRIGGERS,
        false,
    ),
    sheet("navlink", navlink::styles, navlink::TRIGGERS, false),
    sheet("stepper", stepper::styles, stepper::TRIGGERS, false),
    sheet("sortable", sortable::styles, sortable::TRIGGERS, false),
    sheet("tree", tree::styles, tree::TRIGGERS, false),
    sheet("modal", modal::styles, modal::TRIGGERS, false),
    sheet("drawer", drawer::styles, drawer::TRIGGERS, false),
    sheet(
        "notification",
        notification::styles,
        notification::TRIGGERS,
        false,
    ),
    sheet("popover", popover::styles, popover::TRIGGERS, false),
    sheet(
        "dropdown_menu",
        dropdown_menu::styles,
        dropdown_menu::TRIGGERS,
        false,
    ),
    sheet(
        "context_menu",
        context_menu::styles,
        context_menu::TRIGGERS,
        true,
    ),
    sheet(
        "hover_card",
        hover_card::styles,
        hover_card::TRIGGERS,
        false,
    ),
    sheet(
        "loading_overlay",
        loading_overlay::styles,
        loading_overlay::TRIGGERS,
        false,
    ),
    sheet(
        "borderless_window",
        borderless_window::styles,
        borderless_window::TRIGGERS,
        true,
    ),
    sheet(
        "floating_panel",
        floating_panel::styles,
        floating_panel::TRIGGERS,
        false,
    ),
    sheet(
        "app_menu_bar",
        app_menu_bar::styles,
        app_menu_bar::TRIGGERS,
        true,
    ),
];

const fn sheet(
    name: &'static str,
    css: fn() -> String,
    triggers: &'static [&'static str],
    chrome: bool,
) -> ComponentSheet {
    ComponentSheet {
        name,
        css,
        triggers,
        chrome,
    }
}

/// Generate all component CSS styles: every [`CATALOG`] sheet, in order.
pub fn generate_all_component_styles() -> String {
    let mut css = String::with_capacity(32768);
    for sheet in &CATALOG {
        css.push_str(&(sheet.css)());
    }
    css
}

/// The sheets of rinch's own window chrome: the DOM menu bar, the borderless
/// window's frame and title bar, and the text context menu. Part of
/// [`generate_all_component_styles`], and the part
/// `ComponentStyles::Off` keeps (#2208): the shell sizes the space it
/// reserves for the menu bar from these rules (`MENU_BAR_HEIGHT`), so they
/// are rinch's chrome, not components an app restyles.
pub fn generate_chrome_styles() -> String {
    let mut css = String::new();
    for sheet in CATALOG.iter().filter(|s| s.chrome) {
        css.push_str(&(sheet.css)());
    }
    css
}
