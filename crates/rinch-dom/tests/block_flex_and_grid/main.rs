//! rinch-dom's tests of block, float, list, flex and grid layout and intrinsic sizing, as one test program.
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
mod grid_flex_text_items_2443_2411_tests;
mod grid_named_lines_2704_tests;
mod intrinsic_sizing_twin_tests;
mod justify_items_1511_tests;
mod layout_tests;
mod list_item_marker_725_tests;
mod list_item_trailing_space_tests;
mod list_marker_outside_1356_tests;
mod list_ordinal_attribute_tests;
mod shrink_to_fit_overflow_height_2425_tests;
mod sibling_scaling_tests;
mod taffy_014_layout_changes_tests;
mod webkit_box_1703_tests;
mod webkit_box_2581_tests;

#[path = "../support/program_modules.rs"]
mod program_modules;

/// Every `.rs` file in this directory is declared by a `mod` line above, and
/// every `mod` line names a file that exists.
#[test]
fn every_file_is_a_module() {
    program_modules::assert_every_file_is_a_module(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/block_flex_and_grid"),
        include_str!("main.rs"),
        24,
    );
}
