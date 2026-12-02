//! rinch-dom's tests of scrolling, scrollable overflow and transforms, as one test program.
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

mod contents_scroll_extent_tests;
mod deep_overflow_kept_2054_tests;
mod deep_overflow_kept_records_2054_tests;
mod fractional_scale_box_snap_2368_tests;
mod identity_transform_tests;
mod inline_transform_tests;
mod rtl_scroll_container_tests;
mod scroll_clamp_after_layout_tests;
mod scroll_device_snap_1543_tests;
mod scroll_range_descendants_2054_tests;
mod scroll_range_margin_transform_776_tests;
mod scrollable_overflow_tests;
mod scrollbar_over_hoisted_1717_review_tests;
mod scrollbar_over_hoisted_1717_tests;
mod scroller_clip_cull_tests;
mod subpixel_overflow_2116_tests;
mod transform_3d_tests;
mod transform_interpolation_tests;
mod transform_none_2724_tests;
mod transformed_subtree_damage_tests;
mod zero_box_descendants_1696_tests;

#[path = "../support/program_modules.rs"]
mod program_modules;

/// Every `.rs` file in this directory is declared by a `mod` line above, and
/// every `mod` line names a file that exists.
#[test]
fn every_file_is_a_module() {
    program_modules::assert_every_file_is_a_module(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/scroll_and_transforms"),
        include_str!("main.rs"),
        15,
    );
}
