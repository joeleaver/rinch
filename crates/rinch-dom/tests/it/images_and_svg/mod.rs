//! rinch-dom's tests of images, replaced elements and SVG.
//!
//! A module of rinch-dom's one integration-test program (`tests/it/main.rs`;
//! `docs/internals/ci.md`, "rinch-dom's test programs"). Each module here was a
//! test program of its own until 2026-12-01, and this area a program of its own
//! until 2026-12-03.

mod background_image_request_tests;
#[cfg(feature = "software-renderer")]
mod background_image_tile_sampling_tests;
mod block_replaced_image_tests;
mod child_list_replaced_1440_tests;
#[cfg(feature = "software-renderer")]
mod half_pixel_image_blit_2254_tests;
mod image_cache_release_now_tests;
#[cfg(feature = "software-renderer")]
mod image_cache_retention_tests;
mod image_cache_unused_budget_tests;
#[cfg(feature = "software-renderer")]
mod image_decode_size_3234_tests;
#[cfg(feature = "software-renderer")]
mod image_draws_2769_tests;
#[cfg(feature = "software-renderer")]
mod image_minify_2456_tests;
#[cfg(feature = "software-renderer")]
mod image_minify_2747_tests;
mod image_orientation_2785_tests;
#[cfg(feature = "software-renderer")]
mod img_content_box_2311_tests;
#[cfg(feature = "software-renderer")]
mod img_placeholder_mail_2313_tests;
#[cfg(feature = "software-renderer")]
mod opaque_image_copy_differential_tests;
#[cfg(feature = "software-renderer")]
mod opaque_image_copy_tests;
#[cfg(feature = "software-renderer")]
mod replaced_inline_tests;
mod replaced_items_flex_grid_abs_2700_tests;
mod ring_fill_rule_1865_tests;
mod svg_3308_support;
mod svg_computed_json_3333_tests;
mod svg_geometry_3308_tests;
#[cfg(feature = "software-renderer")]
mod svg_groups_transforms_shapes_1538_1539_tests;
#[cfg(feature = "software-renderer")]
mod svg_paint_var_1800_tests;
#[cfg(feature = "software-renderer")]
mod svg_path_errors_discrete_3320_3321_tests;
mod svg_size_attributes_1797_tests;
mod svg_stroke_cascade_3308_tests;
#[cfg(feature = "software-renderer")]
mod svg_thin_strokes_2344_tests;
mod svg_transform_3308_tests;
mod svg_type_selector_tests;
