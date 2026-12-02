//! rinch-dom's tests of the inline formatting context: anonymous boxes, atomic inlines, line boxes, ellipsis and vertical alignment, as one test program.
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

mod anon_box_contents_flatten_tests;
mod anon_box_flattened_classification_tests;
mod anon_box_out_of_tree_tests;
mod atomic_inline_baseline_663_tests;
mod atomic_inline_calc_max_width_2146_2140_tests;
mod atomic_inline_cb_sizes_tests;
mod atomic_inline_content_sized_cb_1476_tests;
mod atomic_inline_line_box_tests;
mod atomic_inline_tests;
mod atomic_inline_vertical_margin_tests;
mod ellipsis_anonymous_box_tests;
mod ellipsis_display_flip_tests;
mod ellipsis_overflowing_line_tests;
mod ellipsis_route_tests;
mod ellipsis_text_ranges_1065_tests;
mod empty_line_strut_tests;
mod hidden_last_inline_tests;
mod ifc_anonymous_box_tests;
mod ifc_classifier_tests;
mod ifc_contents_transparency_tests;
mod ifc_leaf_invariant_tests;
mod ifc_out_of_flow_tests;
mod ifc_reattach_tests;
mod ifc_text_member_stale_box_tests;
mod ifc_unconstrained_width_skip_tests;
mod incremental_text_layout_oracle_tests;
mod inline_block_baseline_2475_tests;
mod inline_block_shrink_to_fit_658_tests;
mod inline_edge_space_offset_tests;
mod inline_edge_space_tests;
mod inline_flex_first_baseline_2580_tests;
mod inline_outline_2973_tests;
mod inline_strut_1463_tests;
mod inline_tests;
mod negative_inline_margin_tests;
mod percent_atomic_inline_record_2136_tests;
mod scoped_ifc_scenario_tests;
mod split_inline_predicate_tests;
mod vertical_align_line_box_tests;
mod vertical_align_tests;

#[path = "../support/program_modules.rs"]
mod program_modules;

/// Every `.rs` file in this directory is declared by a `mod` line above, and
/// every `mod` line names a file that exists.
#[test]
fn every_file_is_a_module() {
    program_modules::assert_every_file_is_a_module(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/inline_formatting"),
        include_str!("main.rs"),
        30,
    );
}
