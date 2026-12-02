//! rinch-dom's tests of painting backgrounds, borders, shadows, filters and the paint phases, as one test program.
//!
//! Each module here was a test program of its own (`tests/<name>.rs`) until
//! 2026-12-01. Every integration-test program is a separate link of rinch-dom
//! and its whole dependency graph, so a module costs far less build time and
//! disk than a program (the measurements are in `docs/internals/ci.md`,
//! "rinch-dom's test programs").
//!
//! What a module may not assume any more is that it is alone in its process.
//! Its tests run on the default test threads beside every other module's, so
//! process-wide state is shared: the one scan of the system fonts
//! (`fonts::system_font_scans`), `fonts::refresh_system_fonts`, the image
//! scheme registry, and anything else behind a `static`. A test that counts,
//! changes or resets such state, or sets environment variables, stays a
//! program of its own. Fonts a test registers go into its own document's
//! collection, and perf counters are per document, so those are safe here. A
//! module's relative paths start one directory down:
//! `include_bytes!("../../assets/…")`.
//!
//! `every_file_is_a_module` (below) fails for a file in this directory that no
//! `mod` line reaches: cargo would not build it, and its tests would silently
//! not run.

mod backdrop_filter_2719_tests;
mod backdrop_kept_raster_2719_tests;
mod background_blend_2221_tests;
mod background_data_url_2100_tests;
mod background_layers_1142_tests;
mod background_position_tests;
mod background_subpixel_1151_tests;
mod background_tile_cache_eviction_1156_tests;
mod background_tiling_device_tests;
mod border_bevel_review_tests;
mod border_bevel_tests;
mod border_dashes_2371_tests;
mod border_edges_2344_tests;
mod border_radius_shape_977_tests;
mod border_square_corner_tests;
mod box_shadow_inset_tests;
mod box_shadow_order_tests;
mod box_shadow_outside_border_box_976_tests;
mod box_shadow_spread_radius_tests;
mod filter_blur_2719_tests;
mod filter_kept_raster_2719_tests;
mod inline_filter_gradient_2869_tests;
mod paint_phases_2276_tests;
mod paint_tests;
mod skia_painter_oracle_tests;
mod stale_node_id_paint_tests;
mod ua_hr_paint_tests;
mod var_text_paint_filter_2820_tests;
mod visibility_hidden_paint_tests;

// Support that more than one module here uses, declared once: one file
// loaded as two modules of a program is clippy's `duplicate_mod`.
#[path = "../support/filter_2719_chrome.rs"]
mod filter_2719_chrome;

#[path = "../support/program_modules.rs"]
mod program_modules;

/// Every `.rs` file in this directory is declared by a `mod` line above, and
/// every `mod` line names a file that exists.
#[test]
fn every_file_is_a_module() {
    program_modules::assert_every_file_is_a_module(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/paint_and_effects"),
        include_str!("main.rs"),
        21,
    );
}
