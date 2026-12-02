//! rinch-dom's tests of absolute, fixed and relative positioning: containing blocks, insets and the static position, as one test program.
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

mod abs_calc_inset_auto_cb_1789_tests;
mod abs_calc_inset_review_1979_tests;
mod abs_containing_block_tests;
mod abs_grid_area_2377_tests;
mod abs_inline_containing_block_tests;
mod abs_scroll_range_770_tests;
mod abs_shrink_to_fit_1404_tests;
mod absolute_escape_2815_tests;
mod display_contents_containing_block_tests;
mod fixed_escape_549_tests;
mod fixed_in_transform_1372_tests;
mod fixed_margins_2376_tests;
mod fixed_shrink_to_fit_893_tests;
mod hoisted_absolute_scroll_range_tests;
mod inline_img_percent_insets_2442_tests;
mod nested_fractional_insets_2437_tests;
mod oof_percent_bases_tests;
mod out_of_flow_in_inline_tests;
mod positioned_inline_paint_2819_tests;
mod relative_inline_offset_2346_tests;
mod static_position_flex_1492_tests;
mod static_position_tests;

#[path = "../support/program_modules.rs"]
mod program_modules;

/// Every `.rs` file in this directory is declared by a `mod` line above, and
/// every `mod` line names a file that exists.
#[test]
fn every_file_is_a_module() {
    program_modules::assert_every_file_is_a_module(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/positioning"),
        include_str!("main.rs"),
        16,
    );
}
