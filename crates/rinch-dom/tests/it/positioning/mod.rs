//! rinch-dom's tests of absolute, fixed and relative positioning: containing blocks, insets and the static position.
//!
//! A module of rinch-dom's one integration-test program (`tests/it/main.rs`;
//! `docs/internals/ci.md`, "rinch-dom's test programs"). Each module here was a
//! test program of its own until 2026-12-01, and this area a program of its own
//! until 2026-12-03.

mod abs_calc_inset_auto_cb_1789_tests;
mod abs_calc_inset_review_1979_tests;
mod abs_containing_block_tests;
mod abs_grid_area_2377_tests;
mod abs_inline_containing_block_tests;
mod abs_scroll_range_770_tests;
mod abs_shrink_to_fit_1404_tests;
#[cfg(feature = "software-renderer")]
mod absolute_escape_2815_tests;
mod display_contents_containing_block_tests;
#[cfg(feature = "software-renderer")]
mod fixed_escape_549_tests;
mod fixed_in_transform_1372_tests;
mod fixed_margins_2376_tests;
mod fixed_shrink_to_fit_893_tests;
mod hoisted_absolute_scroll_range_tests;
mod inline_img_percent_insets_2442_tests;
mod nested_fractional_insets_2437_tests;
mod oof_percent_bases_tests;
mod out_of_flow_in_inline_tests;
#[cfg(feature = "software-renderer")]
mod positioned_inline_paint_2819_tests;
mod relative_atomic_inline_3956_tests;
mod relative_inline_offset_2346_tests;
mod static_position_flex_1492_tests;
mod static_position_tests;
