//! The keyboard, the focus and presses: who gets a key, what a press focuses.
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

mod app_key_1784;
mod element_key_1678;
mod enter_leave_2671;
mod field_label_focus_2034;
mod focus_move_listener_reentry;
mod focused_node_displaced_1478;
mod focused_value_write;
mod if_let_focus_2105;
mod key_layout_map_3062;
mod key_order_3062;
mod keyboard_activation;
mod label_onclick_2033;
mod live_value_web;
mod move_keeps_focus_1483;
mod nofocus;
mod overlay_editor_focus_1126;
mod overlay_focus;
mod per_root_slots_2811;
mod press_focus_1146;
mod press_focus_1580_review;
mod press_focus_1580_review2;
mod press_focus_1580_round2;
mod review_1481_modal;
mod review_1481_probes;
mod right_press_click_1093;
mod text_selection_range_552;
mod trap_focus;
mod wrong_event_interface;
