//! rinch-dom's tests of painting backgrounds, borders, shadows, filters and the paint phases.
//!
//! A module of rinch-dom's one integration-test program (`tests/it/main.rs`;
//! `docs/internals/ci.md`, "rinch-dom's test programs"). Each module here was a
//! test program of its own until 2026-12-01, and this area a program of its own
//! until 2026-12-03.

#[cfg(feature = "software-renderer")]
mod backdrop_filter_2719_tests;
#[cfg(feature = "software-renderer")]
mod backdrop_kept_raster_2719_tests;
#[cfg(feature = "software-renderer")]
mod background_blend_2221_tests;
mod background_data_url_2100_tests;
#[cfg(feature = "software-renderer")]
mod background_layers_1142_tests;
#[cfg(feature = "software-renderer")]
mod background_position_tests;
#[cfg(feature = "software-renderer")]
mod background_subpixel_1151_tests;
#[cfg(feature = "software-renderer")]
mod background_tile_cache_eviction_1156_tests;
#[cfg(feature = "software-renderer")]
mod background_tiling_device_tests;
#[cfg(feature = "software-renderer")]
mod border_bevel_review_tests;
#[cfg(feature = "software-renderer")]
mod border_bevel_tests;
#[cfg(feature = "software-renderer")]
mod border_dashes_2371_tests;
#[cfg(feature = "software-renderer")]
mod border_edges_2344_tests;
#[cfg(feature = "software-renderer")]
mod border_radius_shape_977_tests;
#[cfg(feature = "software-renderer")]
mod border_square_corner_tests;
#[cfg(feature = "software-renderer")]
mod box_shadow_inset_tests;
#[cfg(feature = "software-renderer")]
mod box_shadow_order_tests;
#[cfg(feature = "software-renderer")]
mod box_shadow_outside_border_box_976_tests;
#[cfg(feature = "software-renderer")]
mod box_shadow_spread_radius_tests;
#[cfg(feature = "software-renderer")]
mod filter_blur_2719_tests;
#[cfg(feature = "software-renderer")]
mod filter_kept_raster_2719_tests;
#[cfg(feature = "software-renderer")]
mod inline_filter_gradient_2869_tests;
#[cfg(feature = "software-renderer")]
mod paint_phases_2276_tests;
#[cfg(feature = "software-renderer")]
mod paint_tests;
#[cfg(feature = "software-renderer")]
mod skia_oracle_support;
#[cfg(feature = "software-renderer")]
mod skia_painter_damage_oracle_tests;
#[cfg(feature = "software-renderer")]
mod skia_painter_oracle_tests;
#[cfg(feature = "software-renderer")]
mod stale_node_id_paint_tests;
#[cfg(feature = "software-renderer")]
mod ua_hr_paint_tests;
mod var_text_paint_filter_2820_tests;
#[cfg(feature = "software-renderer")]
mod visibility_hidden_paint_tests;

// Support that more than one module here uses, declared once: one file
// loaded as two modules of a program is clippy's `duplicate_mod`.
#[path = "../../support/filter_2719_chrome.rs"]
mod filter_2719_chrome;
