//! rinch-dom's tests of clipping, stacking, damage and the paint culls, as one test program.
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

mod clip_chain_tests;
mod clip_elision_inline_background_1762_tests;
mod clip_elision_shifted_ink_1817_tests;
mod clip_elision_tests;
mod clip_predicate_tests;
mod damage_attribution_s4_tests;
mod damage_clip_pipeline_tests;
mod display_contents_stacking_tests;
mod game_viewport_base_split_1866_tests;
mod hidden_subtree_cull_2137_tests;
mod highlight_owner_2666_tests;
mod inline_filter_damage_2869_tests;
mod moved_static_subtree_damage_2222_tests;
mod nowrap_alignment_damage_1237_tests;
mod offscreen_cull_tests;
mod one_draw_per_box_tests;
mod opacity_layer_clip_tests;
mod paint_layout_agreement_tests;
mod positioned_row_cull_1719_tests;
mod read_only_highlight_tests;
mod selection_highlight_tiling_1106_tests;
mod split_surface_painter_1865_tests;
mod stacking_tests;
mod text_line_cull_2314_tests;
mod text_restyle_damage_2734_tests;
mod viewport_hole_rounded_corner_1030_tests;
mod window_tiles_tests;
mod zero_collapsed_clip_tests;

#[path = "../support/program_modules.rs"]
mod program_modules;

/// Every `.rs` file in this directory is declared by a `mod` line above, and
/// every `mod` line names a file that exists.
#[test]
fn every_file_is_a_module() {
    program_modules::assert_every_file_is_a_module(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/clip_damage_and_culling"),
        include_str!("main.rs"),
        21,
    );
}
