//! rinch-dom's tests of block, float, list, flex and grid layout and intrinsic sizing.
//!
//! A module of rinch-dom's one integration-test program (`tests/it/main.rs`;
//! `docs/internals/ci.md`, "rinch-dom's test programs"). Each module here was a
//! test program of its own until 2026-12-01, and this area a program of its own
//! until 2026-12-03.

mod abspos_stretch_room_3844_3845_tests;
mod aspect_ratio_1286_tests;
mod body_flex_basis_tests;
mod box_sizing_1278_tests;
mod default_object_size_tests;
mod empty_block_height_tests;
mod filled_block_height_tests;
mod fit_content_flex_tests;
mod fit_content_wrapped_2330_tests;
mod flex_baseline_tests;
mod float_breakable_word_indent_2378_tests;
mod float_intrinsic_width_2322_tests;
mod float_line_drop_2331_tests;
mod float_room_round3_tests;
mod float_size_pass_2313_tests;
mod float_tests;
mod flow_root_2351_tests;
mod grid_auto_tracks_2716_tests;
mod grid_contents_and_min_size_2138_2139_tests;
#[cfg(feature = "software-renderer")]
mod grid_flex_text_items_2443_2411_tests;
mod grid_named_lines_2704_tests;
mod grid_track_sizing_3944_tests;
mod intrinsic_sizing_twin_tests;
mod justify_items_1511_tests;
mod layout_tests;
mod list_item_marker_725_tests;
#[cfg(feature = "software-renderer")]
mod list_item_trailing_space_tests;
#[cfg(feature = "software-renderer")]
mod list_marker_outside_1356_tests;
#[cfg(feature = "software-renderer")]
mod list_marker_review_2271_tests;
mod list_ordinal_attribute_tests;
mod min_max_sizing_keywords_edge_tests;
mod min_max_sizing_keywords_tests;
#[cfg(feature = "software-renderer")]
mod shrink_to_fit_overflow_height_2425_tests;
mod sibling_scaling_tests;
mod taffy_014_layout_changes_tests;
#[cfg(feature = "software-renderer")]
mod webkit_box_1703_tests;
#[cfg(feature = "software-renderer")]
mod webkit_box_2581_tests;
