//! rinch-dom's tests of tables, form controls and their presentational attributes.
//!
//! A module of rinch-dom's one integration-test program (`tests/it/main.rs`;
//! `docs/internals/ci.md`, "rinch-dom's test programs"). Each module here was a
//! test program of its own until 2026-12-01, and this area a program of its own
//! until 2026-12-03.

mod boolean_attribute_readers;
mod compressible_replaced_min_content_tests;
mod compressible_shrink_to_fit_tests;
#[cfg(feature = "software-renderer")]
mod control_element_children_tests;
mod control_normal_line_3720_tests;
mod disabled_only_on_controls_3874_tests;
mod form_control_intrinsic_height_tests;
mod form_control_intrinsic_width_tests;
#[cfg(feature = "software-renderer")]
mod form_control_text_child_tests;
mod form_control_text_producer_320_tests;
mod form_control_unstretched_width_tests;
mod inline_table_cell_tests;
mod inline_table_cell_vertical_align_2514_tests;
mod input_value_sanitization_1554_tests;
mod legacy_attribute_values_tests;
mod picker_and_select_height_3791_tests;
mod presentational_size_hints_review_tests;
mod presentational_size_hints_tests;
mod range_intrinsic_size_3738_tests;
mod regress_017_table_columns_tests;
mod select_author_sizing_1129_tests;
#[cfg(feature = "software-renderer")]
mod select_closed_review_tests;
#[cfg(feature = "software-renderer")]
mod select_intrinsic_size_tests;
mod select_label_resize_1128_tests;
#[cfg(feature = "software-renderer")]
mod select_label_text_1130_tests;
mod select_review_1739_tests;
mod select_selectedness_tests;
mod select_tests;
mod table_auto_column_shares_2280_tests;
#[cfg(feature = "software-renderer")]
mod table_beside_float_2397_tests;
mod table_block_cell_2288_tests;
mod table_caption_outer_height_2596_tests;
#[cfg(feature = "software-renderer")]
mod table_caption_spacing_and_imposed_height_tests;
mod table_cell_max_width_2264_tests;
mod table_column_weights_2141_tests;
mod table_direction_routes_tests;
mod table_display_tests;
mod table_height_provenance_3869_tests;
mod table_layout_tests;
mod table_outer_size_tests;
mod table_percent_columns_2333_tests;
mod table_row_baseline_2359_tests;
mod table_row_baseline_growth_2598_tests;
mod table_row_height_tests;
mod table_row_heights_2312_tests;
mod table_stretch_captions_3857_tests;
mod table_width_distribution_2306_tests;
mod textarea_calc_em_715_tests;
mod textarea_field_sizing_3203_tests;
mod textarea_field_sizing_wrap_width_3203_tests;
mod textarea_line_bounds_3264_tests;
#[cfg(feature = "software-renderer")]
mod textarea_line_break_2387_tests;
mod ua_form_control_defaults_tests;
