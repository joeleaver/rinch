//! rinch-dom's tests of line breaking and white space: break opportunities, NBSP, soft hyphens, `<wbr>`, justification and spacing, as one test program.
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

mod atomic_inline_soft_wrap_1238_differential;
mod atomic_inline_soft_wrap_1238_tests;
mod break_word_min_content_2363_tests;
mod justify_hanging_spaces_1056_tests;
mod letter_word_spacing_tests;
mod ligature_break_2381_tests;
mod line_separator_inline_tests;
mod nbsp_glue_line_break_tests;
mod nbsp_glue_oracle_tests;
mod nbsp_glue_property_tests;
mod nbsp_line_box_review_tests;
mod nbsp_line_box_tests;
mod nowrap_root_wrapping_descendant_tests;
mod nowrap_seam_breaks_tests;
mod overflowing_box_line_end_1081_tests;
mod per_element_white_space_tests;
mod percent_letter_word_spacing_tests;
mod pre_space_seams_1243_differential;
mod pre_space_seams_1243_tests;
mod soft_hyphen_2614_tests;
mod soft_hyphen_2654_tests;
mod soft_hyphen_seams_2604_tests;
mod tab_stop_1122_tests;
mod text_align_trailing_spaces_1042_tests;
mod text_leaf_white_space_1279_tests;
mod trailing_forced_break_tests;
mod url_line_break_2369_tests;
mod wbr_empty_line_2944_tests;
mod wbr_white_space_2944_differential;
mod white_space_break_spaces_1043_tests;
mod word_break_line_break_2388_tests;
mod zero_width_line_break_2382_tests;

#[path = "../support/program_modules.rs"]
mod program_modules;

/// Every `.rs` file in this directory is declared by a `mod` line above, and
/// every `mod` line names a file that exists.
#[test]
fn every_file_is_a_module() {
    program_modules::assert_every_file_is_a_module(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/line_breaking"),
        include_str!("main.rs"),
        24,
    );
}
