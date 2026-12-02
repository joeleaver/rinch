//! rinch-dom's tests of the node tree's lifecycle: insertion, detach, discard, reinsertion, stale ids and `display` toggles, as one test program.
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

mod contents_blockification_tests;
mod detached_ifc_state_tests;
mod discard_churn_tests;
mod discard_reclaims_tests;
mod display_contents_detach_tests;
mod display_contents_toggle_tests;
mod display_none_ghost_tests;
mod display_none_ifc_root_tests;
mod dom_tests;
mod frozen_box_remeasure_tests;
mod incremental_matches_fresh_tests;
mod insert_after_in_place_tests;
mod late_child_reissued_id_1490_tests;
mod move_out_of_document_tests;
mod presence_pair_removal_tests;
mod reinsertion_handle_tests;
mod stale_layout_history_2144_tests;
mod stale_node_id_tests;
mod stale_side_table_2748_tests;
mod taffy_child_index_tests;
mod taffy_reachability_tests;
mod virtualization_tests;

#[path = "../support/program_modules.rs"]
mod program_modules;

/// Every `.rs` file in this directory is declared by a `mod` line above, and
/// every `mod` line names a file that exists.
#[test]
fn every_file_is_a_module() {
    program_modules::assert_every_file_is_a_module(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/dom_lifecycle"),
        include_str!("main.rs"),
        16,
    );
}
