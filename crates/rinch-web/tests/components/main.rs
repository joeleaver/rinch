//! rinch-components and `HtmlView` in a real browser.
//!
//! Each module runs in a page of its own (`support/page_frame.rs`).
#![cfg(target_arch = "wasm32")]

wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

#[path = "../support/page_frame.rs"]
mod page_frame;

mod color_input_dismiss;
mod color_input_focus_leave_1572;
mod color_input_hidden_escape_802;
mod drawer_animation;
mod dropdown_viewport_1764;
mod html_view_isolation_2357;
mod html_view_links_2213;
mod html_view_user_sheet;
mod menu_bar_bare_chord;
mod menu_bar_shortcuts;
mod menu_sub_2214;
mod nested_css_hooks;
mod review_1527_menu_check;
mod review_1601_tree_keys;
mod select_keyboard;
mod tabs_css_hooks;
