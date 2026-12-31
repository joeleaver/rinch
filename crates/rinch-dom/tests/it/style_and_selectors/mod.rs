//! rinch-dom's tests of the cascade, selectors, pseudo-elements, computed values and restyling.
//!
//! A module of rinch-dom's one integration-test program (`tests/it/main.rs`;
//! `docs/internals/ci.md`, "rinch-dom's test programs"). Each module here was a
//! test program of its own until 2026-12-01, and this area a program of its own
//! until 2026-12-03.

mod attr_case_insensitive_selector_tests;
mod attribute_name_case_tests;
mod attribute_snapshot_nested_3541_tests;
mod attribute_snapshot_skip_3527_tests;
mod attribute_storage_tests;
mod calc_tests;
mod computed_style_tests;
#[cfg(feature = "software-renderer")]
mod contents_wrapper_inherited_style_tests;
mod detached_style_roots_tests;
#[cfg(feature = "software-renderer")]
mod empty_content_pseudo_tests;
mod focus_visible_text_fields_3758_tests;
mod focus_visible_user_modify_3768_tests;
#[cfg(feature = "software-renderer")]
mod generated_boxes_survive_text_1630_tests;
mod has_3604_3611_tests;
mod has_child_list_twin_3598_tests;
mod has_edits_4002_tests;
mod has_structural_3551_tests;
mod id_selector_tests;
mod identical_attribute_write_tests;
mod inline_style_case_tests;
mod inline_style_cssom_block_tests;
mod inner_html_char_refs_2239_tests;
mod late_stylesheet_884_tests;
#[cfg(feature = "software-renderer")]
mod mid_frame_4005_tests;
mod pseudo_contents_removal_tests;
#[cfg(feature = "software-renderer")]
mod pseudo_contents_removal_two_pseudos_tests;
#[cfg(feature = "software-renderer")]
mod pseudo_element_style_tests;
#[cfg(feature = "software-renderer")]
mod pseudo_generated_order_1629_tests;
#[cfg(feature = "software-renderer")]
mod pseudo_inline_custom_props_888_tests;
mod query_selector_1796_tests;
mod recascade_only_2571_tests;
#[cfg(feature = "software-renderer")]
mod reinserted_subtree_style_tests;
mod rem_tests;
mod root_element_scroll_style_3512_tests;
mod root_element_style_3190_tests;
mod root_element_viewport_3500_3501_tests;
mod scroll_snap_properties_tests;
mod set_style_shorthand_overlap_tests;
mod sibling_attr_restyle_tests;
mod sibling_class_restyle_tests;
mod state_pseudo_class_tests;
mod style_isolation_flag_2357_tests;
mod style_sheet_order_2694_tests;
mod tag_name_case_tests;
mod theme_var_precedence_tests;
mod ua_block_defaults_tests;
mod ua_heading_typography_tests;
mod ua_strong_bolder_tests;
mod user_select_cascade_2231_tests;
mod vertical_align_restyle_tests;
mod viewport_restyle_tests;
