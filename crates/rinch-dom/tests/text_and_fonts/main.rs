//! rinch-dom's tests of fonts, glyph rendering and text decoration and shadows, as one test program.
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

mod color_bitmap_glyph_804_tests;
mod colr_glyph_3151_tests;
mod emoji_presentation_family_tests;
mod faux_bold_2296_tests;
mod faux_bold_threshold_2343;
mod font_family_serialization_tests;
mod font_metric_units_2422_tests;
mod font_weight_normal_tests;
mod glyph_atlas_2286_tests;
mod glyph_atlas_font_reload_tests;
mod glyph_premultiply_tests;
mod glyph_y_ydown_tests;
mod half_pixel_glyph_blit_tests;
mod inkless_chars_3148_tests;
mod late_font_registration_text_remeasure_tests;
mod missing_family_fallback_tests;
mod parley_retained_bytes_tests;
mod spelling_marks_tests;
mod stem_darkening_2286_tests;
mod text_shadow_blur_tests;
mod text_shadow_hidpi_tests;
mod text_shadow_inline_tests;
mod text_shadow_mask_cache_tests;
mod text_shadow_paint_order_tests;
mod text_tests;
mod underline_offset_tests;
mod var_rewrite_family_2870_tests;
mod wavy_decoration_propagation_tests;
mod wavy_underline_tests;

#[path = "../support/program_modules.rs"]
mod program_modules;

/// Every `.rs` file in this directory is declared by a `mod` line above, and
/// every `mod` line names a file that exists.
#[test]
fn every_file_is_a_module() {
    program_modules::assert_every_file_is_a_module(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/text_and_fonts"),
        include_str!("main.rs"),
        18,
    );
}
