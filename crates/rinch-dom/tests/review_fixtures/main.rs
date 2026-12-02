//! rinch-dom's tests of the fixtures and probes written during reviews of layout and paint fixes, as one test program.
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

mod review2_1409_tests;
mod review2_1434_tests;
mod review2_1488_fixtures;
mod review2_1510_1010_fixtures;
mod review2_1673_fixtures;
mod review2_2213_layout_tests;
mod review_1333_real_repro;
mod review_1477_fixtures;
mod review_1488_fixtures;
mod review_1494_fixtures;
mod review_1510_1010_fixtures;
mod review_1587_tests;
mod review_1669_fixtures;
mod review_1670_query_frame_tests;
mod review_1671_tests;
mod review_1673_fixtures;
mod review_1699_probes;
mod review_1713_fixtures;
mod review_1744_probe_tests;
mod review_1754_fixtures;

#[path = "../support/program_modules.rs"]
mod program_modules;

/// Every `.rs` file in this directory is declared by a `mod` line above, and
/// every `mod` line names a file that exists.
#[test]
fn every_file_is_a_module() {
    program_modules::assert_every_file_is_a_module(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/review_fixtures"),
        include_str!("main.rs"),
        15,
    );
}
