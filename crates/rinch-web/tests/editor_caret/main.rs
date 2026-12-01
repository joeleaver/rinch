//! The rich-text editor's geometry: the caret, soft lines, selection rectangles, layout.
//!
//! Each module runs in a page of its own (`support/page_frame.rs`).
#![cfg(target_arch = "wasm32")]

wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

#[path = "../support/engine.rs"]
mod engine;
#[path = "../support/page_frame.rs"]
mod page_frame;

mod caret_after_a_newline_gecko_emulated;
mod caret_before_a_newline;
mod caret_soft_hyphen_wrap_1115;
mod editor_block_order;
mod editor_caret_between_leaves_1116;
mod editor_caret_point_standard_api;
mod editor_hanging_space_caret_1041;
mod editor_image_selection_1120;
mod editor_leaf_dom_point;
mod editor_line_edge_leaves;
mod editor_line_separator_caret;
mod editor_list_item_wrap_1246;
mod editor_margin_anchors_1677;
mod editor_margin_line_box_1677;
mod editor_padded_textblock_1667;
mod editor_selection_highlight_2667;
mod editor_shared_mark_wrappers_1833;
mod editor_soft_line;
mod editor_soft_line_review;
mod editor_table_spans_1182;
mod editor_trailing_break;
