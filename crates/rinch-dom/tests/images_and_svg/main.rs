//! rinch-dom's tests of images, replaced elements and SVG, as one test program.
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

mod background_image_request_tests;
mod background_image_tile_sampling_tests;
mod block_replaced_image_tests;
mod child_list_replaced_1440_tests;
mod half_pixel_image_blit_2254_tests;
mod image_cache_retention_tests;
mod image_draws_2769_tests;
mod image_minify_2456_tests;
mod image_minify_2747_tests;
mod image_orientation_2785_tests;
mod img_content_box_2311_tests;
mod img_placeholder_mail_2313_tests;
mod opaque_image_copy_differential_tests;
mod opaque_image_copy_tests;
mod replaced_inline_tests;
mod replaced_items_flex_grid_abs_2700_tests;
mod ring_fill_rule_1865_tests;
mod svg_groups_transforms_shapes_1538_1539_tests;
mod svg_paint_var_1800_tests;
mod svg_size_attributes_1797_tests;
mod svg_thin_strokes_2344_tests;
mod svg_type_selector_tests;

#[path = "../support/program_modules.rs"]
mod program_modules;

/// Every `.rs` file in this directory is declared by a `mod` line above, and
/// every `mod` line names a file that exists.
#[test]
fn every_file_is_a_module() {
    program_modules::assert_every_file_is_a_module(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/images_and_svg"),
        include_str!("main.rs"),
        15,
    );
}
