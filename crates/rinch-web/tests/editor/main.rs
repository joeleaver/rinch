//! The rich-text editor's behavior: input, keys, links, node views, the context menu.
//!
//! Each module runs in a page of its own (`support/page_frame.rs`).
#![cfg(target_arch = "wasm32")]

wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

#[path = "../support/clipboard.rs"]
mod clipboard;
#[path = "../support/engine.rs"]
mod engine;
#[path = "../support/page_frame.rs"]
mod page_frame;

mod editor_blur;
mod editor_blur_inside_focus_move;
mod editor_code_block_newline_2993;
mod editor_focus_and_reveal;
mod editor_handler_press_focus;
mod editor_history_time_940;
mod editor_image_hover;
mod editor_image_input;
mod editor_in_branch_732;
mod editor_inline_decorations;
mod editor_key_ownership;
mod editor_key_release;
mod editor_link_typing;
mod editor_links;
mod editor_mod_key_3062;
mod editor_native_context_menu;
mod editor_node_decorations;
mod editor_node_view_images;
mod editor_node_views;
mod editor_page_keys_2020;
mod editor_paste_hook;
mod editor_popup_hooks;
mod editor_programmatic_selection;
mod editor_read_only_tab_833;
mod editor_scroll_into_view;
mod editor_selection_before_install;
mod editor_spellcheck_2862;
mod editor_table_keys_1847;
mod editor_touch_tap_compat;
mod editor_unmount_capture;
mod editor_word_delete;
mod node_view_first_mount_2075;
mod review_1436;
mod review_1595;
