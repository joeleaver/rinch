//! rinch-dom's integration tests, as one test program.
//!
//! Every integration-test program is a separate link of rinch-dom and its
//! whole dependency graph, so a module costs far less build time and disk
//! than a program (the measurements are in `docs/internals/ci.md`,
//! "rinch-dom's test programs"). The first fifteen modules are the areas the
//! tests were grouped into on 2026-12-01, each a program of its own until
//! 2026-12-03; the rest were programs of their own until then. A new test
//! file is a module of the area it belongs to (a `mod` line in that area's
//! `mod.rs`), or of this file.
//!
//! **What a module may not assume is that it is alone in its process.** Its
//! tests run on the default test threads beside every other module's, so
//! process-wide state is shared: the one scan of the system fonts
//! (`fonts::system_font_scans`), `fonts::refresh_system_fonts`, the image
//! scheme registry (`register_image_scheme`, `register_rgba`,
//! `reload_image`), the process's reduced-motion preference, colour
//! management's switch, and anything else behind a `static`. A module that
//! uses such state keys it by something of its own (a scheme, a registered
//! name, an image source no other module uses), or takes the lock
//! `support::locks` has for it. Fonts a test registers go into its own
//! document's collection, perf counters are per document, and thread-local
//! caches are per test (libtest runs each test on a thread of its own), so
//! none of those is shared. A test that counts or resets process-wide state,
//! sets environment variables or installs a `#[global_allocator]` is a
//! program of its own (`tests/*.rs`, each saying why in its header). A test
//! that runs this program again in a child process names the child's test by
//! its path below the crate (`support::child::test_name`), since the file's
//! name alone is no longer the program's. A module's relative paths start
//! below `tests/it/`:
//! `include_bytes!("../../assets/…")` from a file here.
//!
//! `every_file_is_a_module` (below) fails for a file under `tests/it/` that no
//! `mod` line reaches: cargo would not build it, and its tests would silently
//! not run.

mod animation_and_transition;
mod bidi_caret_and_selection;
mod block_flex_and_grid;
mod clip_damage_and_culling;
mod dom_lifecycle;
mod forms_and_tables;
mod images_and_svg;
mod inline_formatting;
mod leaf_layouts_across_computes_tests;
mod line_breaking;
mod paint_and_effects;
mod positioning;
mod review_fixtures;
mod scroll_and_transforms;
mod style_and_selectors;
mod text_and_fonts;

mod abs_containing_block_probe_tests;
#[cfg(feature = "software-renderer")]
mod background_layers_review_1741_tests;
#[cfg(feature = "software-renderer")]
mod background_tile_cache_tests;
#[cfg(not(feature = "software-renderer"))]
mod background_tiling_embed_tests;
#[cfg(feature = "software-renderer")]
mod background_tiling_tests;
mod block_in_inline_tests;
#[cfg(feature = "software-renderer")]
mod clip_groups_1645_tests;
mod color_scheme_3277_tests;
mod complex_scripts_tests;
#[cfg(feature = "software-renderer")]
mod conic_gradient_2719_tests;
mod content_sized_wrap_width_tests;
mod contents_splice_review_2142_tests;
#[cfg(feature = "software-renderer")]
mod damage_clip_escape_tests;
#[cfg(feature = "software-renderer")]
mod decoded_rgba_2740_tests;
#[cfg(feature = "software-renderer")]
mod deep_nesting_stack_3177_tests;
mod deep_overflow_kept_fuzz_2054_tests;
#[cfg(feature = "software-renderer")]
mod detach_reset_bench;
mod detached_cascade_bench;
#[cfg(feature = "software-renderer")]
mod ellipsis_paint_cut_1100_tests;
#[cfg(feature = "software-renderer")]
mod float_text_write_3339_tests;
#[cfg(feature = "software-renderer")]
mod frozen_box_remeasure_bench;
#[cfg(feature = "software-renderer")]
mod game_viewport_base_layer_1866_tests;
#[cfg(feature = "software-renderer")]
mod gradient_mask_1798_tests;
mod grid_line_overflow_tests;
mod ifc_text_taffy_leaves_tests;
#[cfg(feature = "color-management")]
mod image_icc_2779_tests;
#[cfg(feature = "color-management")]
mod image_icc_2807_tests;
#[cfg(feature = "software-renderer")]
mod image_rendering_mask_2098_2099_tests;
mod image_scheme_reload_tests;
#[cfg(feature = "software-renderer")]
mod img_placeholder_2309_tests;
mod inline_block_block_container_tests;
#[cfg(feature = "software-renderer")]
mod inline_edge_room_1426_tests;
mod intrinsic_sizing_tests;
#[cfg(feature = "software-renderer")]
mod line_box_metrics_tests;
mod list_item_layout_and_nesting_725_tests;
#[cfg(feature = "software-renderer")]
mod move_reorder_bench;
#[cfg(feature = "software-renderer")]
mod paint_decorations_2396_tests;
#[cfg(feature = "software-renderer")]
mod paint_layout_width_keep_3243_styles_tests;
#[cfg(feature = "software-renderer")]
mod paint_layout_width_keep_3243_tests;
#[cfg(feature = "software-renderer")]
mod paint_layout_width_keep_3249_tests;
#[cfg(feature = "software-renderer")]
mod perf_counter_baselines;
#[cfg(feature = "software-renderer")]
mod perf_has_position_scenarios;
#[cfg(feature = "software-renderer")]
mod perf_held_boxes_3850_scenarios;
#[cfg(feature = "software-renderer")]
mod perf_regression_scenarios;
#[cfg(feature = "software-renderer")]
mod perf_text_cutoff_scenarios;
mod reduced_motion_2209_tests;
#[cfg(feature = "software-renderer")]
mod registered_rgba_same_frame_2857_tests;
#[cfg(feature = "software-renderer")]
mod registered_rgba_two_threads_2860_tests;
mod reload_queue_cost_1473_tests;
#[cfg(feature = "software-renderer")]
mod restyle_invalidation_bench;
mod review_1429_tests;
#[cfg(feature = "software-renderer")]
mod review_1434_tests;
mod review_1494_history;
#[cfg(feature = "software-renderer")]
mod review_1641_clip_prefix_tests;
#[cfg(feature = "software-renderer")]
mod review_1673_probe;
mod review_2213_layout_tests;
#[cfg(feature = "software-renderer")]
mod scoped_ifc_oracle_tests;
#[cfg(feature = "software-renderer")]
mod shared_images_2757_tests;
#[cfg(feature = "software-renderer")]
mod skia_painter_clip_differential_tests;
#[cfg(feature = "software-renderer")]
mod skia_painter_perf_tests;
#[cfg(feature = "software-renderer")]
mod span_shadow_groups_bench;
#[cfg(feature = "software-renderer")]
mod structural_restyle_differential_tests;
mod style_invalidation_bench;
mod style_invalidation_regression_tests;
mod style_invalidation_twin_tests;
#[cfg(feature = "software-renderer")]
mod subpixel_text_2286_tests;
mod svg_image_limits_2111_tests;
#[cfg(feature = "software-renderer")]
mod svg_images_2111_tests;
mod svg_stroke_properties_tests;
#[cfg(feature = "software-renderer")]
mod text_clip_stroke_2719_tests;
mod text_indent_overflow_wrap_2628_2625_tests;
#[cfg(feature = "software-renderer")]
mod text_leaf_review_969_tests;
#[cfg(feature = "software-renderer")]
mod text_residency_inline_tests;
#[cfg(feature = "software-renderer")]
mod text_residency_paint_tests;
#[cfg(feature = "software-renderer")]
mod text_residency_reuse_tests;
#[cfg(feature = "software-renderer")]
mod text_residency_tests;
#[cfg(feature = "software-renderer")]
mod text_write_cutoff_3313_tests;
mod tree_check_hook_tests;
#[cfg(feature = "software-renderer")]
mod visibility_transition_reopen_tests;

mod support;

/// Every `.rs` file under `tests/it/` is declared by a `mod` line of its
/// directory's module file, and every `mod` line names a file that exists.
#[test]
fn every_file_is_a_module() {
    rinch_core::test_program::assert_every_file_is_a_module(".", 500);
}

/// The count on each line of the release tier's GPU job that runs this
/// program is the number of tests it runs, so a pull request that adds or
/// removes one fails here and not after it merged. It lists them, which needs
/// no adapter. Under the `cfg` of `background_tiling_embed_tests`, whose GPU
/// tests the job runs, so in the landing's `--no-default-features` line.
#[cfg(all(not(feature = "software-renderer"), target_os = "linux"))]
#[test]
fn the_release_tier_counts_match() {
    rinch_core::test_program::assert_release_tier_counts(
        ".",
        "../../.github/workflows/release.yml",
        "-p rinch-dom --no-default-features --test it",
    );
}

/// Every GPU test of this program is run by one of the job's lines (#3899).
#[cfg(target_os = "linux")]
#[test]
fn the_release_tier_runs_every_gpu_test() {
    rinch_core::test_program::assert_release_tier_runs_gpu_tests(
        ".",
        "../../.github/workflows/release.yml",
        &["-p rinch-dom --no-default-features --test it"],
        &[],
    );
}
