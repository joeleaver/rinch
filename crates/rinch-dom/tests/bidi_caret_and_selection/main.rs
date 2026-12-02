//! rinch-dom's tests of bidirectional text, caret and selection geometry, and the text and box geometry queries, as one test program.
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

mod bidi_base_and_unicode_bidi_tests;
mod bounding_rect_1779_tests;
mod caret_beside_boxes_tests;
mod dir_attribute_2272_tests;
mod explicit_direction_paragraphs_2962_tests;
mod geometry_queries_2257_tests;
mod inline_box_bidi_2542_tests;
mod inline_fragments_2597_tests;
mod inline_geom_2616_tests;
mod justified_caret_runs_1594_1682_tests;
mod justify_direction_1995_tests;
mod layout_box_in_tests;
mod line_edge_caret_2950_tests;
mod plaintext_paragraphs_2940_tests;
mod selection_rect_line_box_tests;
mod selection_rects_bidi_1114_tests;
mod selection_rects_boxes_1120_tests;
mod text_line_walk_1066_tests;
mod text_over_children_1487_tests;
mod text_query_boxes_2575_tests;

// Support that more than one module here uses, declared once: one file
// loaded as two modules of a program is clippy's `duplicate_mod`.
#[path = "../support/inline_geom_2616.rs"]
mod inline_geom_2616;

#[path = "../support/program_modules.rs"]
mod program_modules;

/// Every `.rs` file in this directory is declared by a `mod` line above, and
/// every `mod` line names a file that exists.
#[test]
fn every_file_is_a_module() {
    program_modules::assert_every_file_is_a_module(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/bidi_caret_and_selection"
        ),
        include_str!("main.rs"),
        15,
    );
}
