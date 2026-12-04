//! The web document and runtime: nodes, rsx control flow, styles, images, tasks, the page itself.
//!
//! Each module runs in a page of its own (`support/page_frame.rs`).
#![cfg(target_arch = "wasm32")]

wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

#[path = "../support/engine.rs"]
mod engine;
#[path = "../support/page_frame.rs"]
mod page_frame;

mod app_ext_1769;
mod app_ext_menu_1769;
mod attribute_name_fold_758;
mod autocomplete_3028;
mod background_blend_2221;
mod boolean_attributes;
mod bounding_rect_and_ref_1779;
mod bounds_signal_1781;
mod branch_reclaim_732;
mod child_list_replaced_1440;
mod confirm_dialog_1773;
mod conic_gradient_2719;
mod doc_forget_2797;
mod for_memo_733;
mod for_memo_733_shapes;
mod handler_task_owner_3027;
mod handler_task_owner_3030;
mod image_rendering_mask_2098_2099;
mod image_sources;
mod img_onerror_2202;
mod init_logging_1773;
mod inner_html_char_refs_2239;
mod inputmode_3048;
mod install_runtime_1956;
mod island_base_styles_3191;
mod layout_box_in_3065;
mod list_row_cleanup;
mod media_muted_754;
mod no_write_handler_theme_234;
mod node_lifetime;
mod node_registry_pruning;
mod owner_scope;
mod password_submit_3048;
mod poll_signal_1773;
mod query_selector_1796;
mod reinsertion;
mod review2_1435;
mod review_1435;
mod review_1435_reentry;
mod review_1486_no_move_before;
mod review_1486_polyfill;
mod review_quoted_attrs_1653;
mod set_style_shorthand_overlap;
mod spawn_local_1767;
mod spellcheck_2862;
mod svg_attribute_fold_758;
mod text_clip_stroke_2719;
mod text_over_children_1487;
mod textarea_text_child;
mod theme_style;
mod window_facts_1770;
mod worker_1772;
mod worker_start_failure_1772;
