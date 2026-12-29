//! rinch-dom's tests of the inline formatting context: anonymous boxes, atomic inlines, line boxes, ellipsis and vertical alignment.
//!
//! A module of rinch-dom's one integration-test program (`tests/it/main.rs`;
//! `docs/internals/ci.md`, "rinch-dom's test programs"). Each module here was a
//! test program of its own until 2026-12-01, and this area a program of its own
//! until 2026-12-03.

mod anon_box_contents_flatten_tests;
mod anon_box_flattened_classification_tests;
mod anon_box_out_of_tree_tests;
mod atomic_inline_baseline_663_tests;
mod atomic_inline_calc_max_width_2146_2140_tests;
mod atomic_inline_cb_sizes_tests;
mod atomic_inline_content_sized_cb_1476_tests;
#[cfg(feature = "software-renderer")]
mod atomic_inline_line_box_tests;
mod atomic_inline_tests;
mod atomic_inline_vertical_margin_tests;
mod ellipsis_anonymous_box_tests;
mod ellipsis_display_flip_tests;
mod ellipsis_overflowing_line_tests;
mod ellipsis_route_tests;
mod ellipsis_shrink_to_fit_tests;
#[cfg(feature = "software-renderer")]
mod ellipsis_text_ranges_1065_tests;
#[cfg(feature = "software-renderer")]
mod empty_line_strut_tests;
mod hidden_last_inline_tests;
#[cfg(feature = "software-renderer")]
mod ifc_anonymous_box_tests;
#[cfg(feature = "software-renderer")]
mod ifc_classifier_tests;
mod ifc_contents_transparency_tests;
mod ifc_leaf_invariant_tests;
#[cfg(feature = "software-renderer")]
mod ifc_out_of_flow_tests;
mod ifc_reattach_tests;
mod ifc_text_member_stale_box_tests;
mod ifc_unconstrained_width_skip_tests;
#[cfg(feature = "software-renderer")]
mod incremental_text_layout_oracle_tests;
mod inline_block_baseline_2475_tests;
mod inline_block_shrink_to_fit_658_tests;
#[cfg(feature = "software-renderer")]
mod inline_edge_space_offset_tests;
#[cfg(feature = "software-renderer")]
mod inline_edge_space_tests;
mod inline_flex_first_baseline_2580_tests;
#[cfg(feature = "software-renderer")]
mod inline_held_boxes_3850_tests;
#[cfg(feature = "software-renderer")]
mod inline_outline_2973_tests;
#[cfg(feature = "software-renderer")]
mod inline_outline_edges_3851_tests;
#[cfg(feature = "software-renderer")]
mod inline_outline_layered_3838_tests;
mod inline_strut_1463_tests;
mod inline_tests;
#[cfg(feature = "software-renderer")]
mod negative_inline_margin_tests;
mod percent_atomic_inline_record_2136_tests;
#[cfg(feature = "software-renderer")]
mod scoped_ifc_scenario_tests;
mod split_inline_predicate_tests;
mod vertical_align_line_box_tests;
mod vertical_align_tests;
