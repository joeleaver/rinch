//! rinch-dom's tests of the cascade, selectors, pseudo-elements, computed values and restyling, as one test program.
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

mod attr_case_insensitive_selector_tests;
mod attribute_name_case_tests;
mod calc_tests;
mod computed_style_tests;
mod contents_wrapper_inherited_style_tests;
mod detached_style_roots_tests;
mod empty_content_pseudo_tests;
mod generated_boxes_survive_text_1630_tests;
mod id_selector_tests;
mod identical_attribute_write_tests;
mod inline_style_case_tests;
mod inline_style_cssom_block_tests;
mod inner_html_char_refs_2239_tests;
mod late_stylesheet_884_tests;
mod pseudo_contents_removal_tests;
mod pseudo_contents_removal_two_pseudos_tests;
mod pseudo_element_style_tests;
mod pseudo_generated_order_1629_tests;
mod pseudo_inline_custom_props_888_tests;
mod query_selector_1796_tests;
mod recascade_only_2571_tests;
mod reinserted_subtree_style_tests;
mod rem_tests;
mod set_style_shorthand_overlap_tests;
mod sibling_attr_restyle_tests;
mod sibling_class_restyle_tests;
mod state_pseudo_class_tests;
mod style_isolation_flag_2357_tests;
mod style_sheet_order_2694_tests;
mod tag_name_case_tests;
mod theme_var_precedence_tests;
mod ua_block_defaults_tests;
mod ua_heading_typography_tests;
mod ua_strong_bolder_tests;
mod user_select_cascade_2231_tests;
mod vertical_align_restyle_tests;
mod viewport_restyle_tests;

#[path = "../support/program_modules.rs"]
mod program_modules;

/// Every `.rs` file in this directory is declared by a `mod` line above, and
/// every `mod` line names a file that exists.
#[test]
fn every_file_is_a_module() {
    program_modules::assert_every_file_is_a_module(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/style_and_selectors"),
        include_str!("main.rs"),
        27,
    );
}
