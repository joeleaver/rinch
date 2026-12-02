//! rinch-dom's tables, form controls and their presentational attributes, as
//! one test program.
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
//! (`fonts::system_font_scans`), `fonts::refresh_system_fonts`, and anything
//! else behind a `static`. A test that counts, changes or resets such state,
//! or sets environment variables, stays a program of its own. Fonts a test
//! registers go into its own document's collection, and perf counters are per
//! document, so those are safe here. A module's relative paths start one
//! directory down: `include_bytes!("../../assets/…")`.
//!
//! `every_file_is_a_module` (below) fails for a file in this directory that no
//! `mod` line reaches: cargo would not build it, and its tests would silently
//! not run.

mod boolean_attribute_readers;
mod compressible_replaced_min_content_tests;
mod compressible_shrink_to_fit_tests;
mod form_control_intrinsic_height_tests;
mod form_control_intrinsic_width_tests;
mod form_control_text_producer_320_tests;
mod form_control_unstretched_width_tests;
mod inline_table_cell_tests;
mod inline_table_cell_vertical_align_2514_tests;
mod input_value_sanitization_1554_tests;
mod legacy_attribute_values_tests;
mod presentational_size_hints_review_tests;
mod presentational_size_hints_tests;
mod regress_017_table_columns_tests;
mod select_author_sizing_1129_tests;
mod select_closed_review_tests;
mod select_intrinsic_size_tests;
mod select_label_resize_1128_tests;
mod select_label_text_1130_tests;
mod select_review_1739_tests;
mod select_selectedness_tests;
mod select_tests;
mod table_auto_column_shares_2280_tests;
mod table_block_cell_2288_tests;
mod table_caption_outer_height_2596_tests;
mod table_caption_spacing_and_imposed_height_tests;
mod table_cell_max_width_2264_tests;
mod table_column_weights_2141_tests;
mod table_direction_routes_tests;
mod table_display_tests;
mod table_layout_tests;
mod table_outer_size_tests;
mod table_percent_columns_2333_tests;
mod table_row_baseline_2359_tests;
mod table_row_height_tests;
mod table_row_heights_2312_tests;
mod table_width_distribution_2306_tests;
mod textarea_calc_em_715_tests;
mod ua_form_control_defaults_tests;

/// Every `.rs` file in this directory is declared by a `mod` line above, and
/// every `mod` line names a file that exists.
#[test]
fn every_file_is_a_module() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/forms_and_tables");
    let declared: std::collections::BTreeSet<&str> = include_str!("main.rs")
        .lines()
        .filter_map(|l| l.strip_prefix("mod ")?.strip_suffix(';'))
        .collect();
    let on_disk: std::collections::BTreeSet<String> = std::fs::read_dir(dir)
        .expect("the program's directory")
        .map(|e| e.expect("a directory entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "rs"))
        .map(|p| p.file_stem().unwrap().to_string_lossy().into_owned())
        .filter(|stem| stem != "main")
        .collect();
    // The positive control: the walk saw the files the `mod` lines name.
    assert!(on_disk.len() > 30, "found only {on_disk:?} in {dir}");
    let undeclared: Vec<_> = on_disk
        .iter()
        .filter(|s| !declared.contains(s.as_str()))
        .collect();
    assert!(
        undeclared.is_empty(),
        "no `mod` line in main.rs reaches {undeclared:?}"
    );
    let missing: Vec<_> = declared.iter().filter(|s| !on_disk.contains(**s)).collect();
    assert!(
        missing.is_empty(),
        "main.rs declares {missing:?}, which have no file"
    );
}
