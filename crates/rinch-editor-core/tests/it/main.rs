//! The integration tests of `rinch-editor-core`: one program, one module per
//! former test file. Each top-level `tests/*.rs` used to be a program of its
//! own, statically linking the whole dependency tree, so one change to a
//! low-level crate relinked dozens of near-identical executables. Run one
//! module with `cargo test -p rinch-editor-core --test it -- <module>::`.
//!
//! The tests run in parallel threads of this one process: a module may not
//! assume it is alone in it (process-wide state such as the panic hook goes
//! through `support`). A file under `tests/it/` that no `mod` line reaches is
//! never compiled; `every_file_is_a_module` below fails on one.
//!
//! `word_segment_cost_1613` needs the test-only `cost-counters` feature, which
//! `cargo test --workspace` turns on through rinch-editor-collab's
//! dev-dependency; the `serde` and `markdown` modules run on `landing.yml`'s
//! `feature-gated-2` line (`--features serde,markdown`).
//! `markdown_write_depth` installs this program's `#[global_allocator]` (with
//! `markdown`); it counts each thread's allocations apart, so a test sees only
//! its own.

mod support;

mod add_mark_excludes_3950;
mod add_row_copies_spans_1244;
mod backspace_selects_atom;
mod batch_step_map;
mod batch_step_review;
mod chrome_keymap_3062;
mod code_block_newline_2993;
#[cfg(feature = "serde")]
mod colspan_cap_on_load;
mod commands_paste_corpus_1249;
mod data_attr_ratchet;
mod data_attrs;
mod data_attrs_leaf_opt_in;
#[cfg(feature = "markdown")]
mod delete_across_depths;
mod delete_open_depths_1930;
#[cfg(feature = "serde")]
mod doc_json_depth_3475;
mod edit_depth_3484;
mod embed_html_fallback;
mod embed_node;
mod gestures;
mod grapheme_1684;
mod history_mapped_steps_1940;
mod history_mapped_steps_fuzz_1941;
mod history_merge_cells_1935;
mod history_peer_edges_1249;
mod history_peer_words_4007;
mod history_perf_remote_1249;
mod history_props_1249;
mod history_remote_1249;
mod history_table_repair_1937;
mod hr_input_rule;
mod html_block_end_br_3096;
mod html_br_line_end_space_3096;
mod html_reader_1394;
mod html_reader_1413;
mod html_reader_clipboard_samples;
mod html_reader_gaps;
mod html_reader_google_docs_3096;
mod html_reader_paste_end_3096;
mod html_reader_review2_1411;
mod html_reader_review3_1411;
mod html_reader_review_1411;
#[cfg(feature = "markdown")]
mod html_reader_review_1411_md;
mod html_reader_review_1448;
mod html_reader_total_1397;
mod html_white_space_wbr_3103;
mod image_html_fallback;
#[cfg(feature = "markdown")]
mod markdown_br_block_3497;
#[cfg(feature = "markdown")]
mod markdown_empty_list_items;
#[cfg(feature = "markdown")]
mod markdown_link_ws_code_3523_3524;
#[cfg(feature = "markdown")]
mod markdown_mark_nesting_3534_3543;
#[cfg(feature = "markdown")]
mod markdown_read_depth_3467;
#[cfg(feature = "markdown")]
mod markdown_round_trip;
#[cfg(feature = "markdown")]
mod markdown_round_trip_fuzz;
#[cfg(feature = "markdown")]
mod markdown_strict_quirks_3507;
#[cfg(feature = "markdown")]
mod markdown_task_br_3553;
#[cfg(feature = "markdown")]
mod markdown_task_lists;
#[cfg(feature = "markdown")]
mod markdown_task_lists_review;
#[cfg(feature = "markdown")]
mod markdown_write_depth;
mod paste_code_heading_range_3679_3680;
mod paste_far_start_3705_3707_3708;
mod paste_far_start_cells_3705;
mod paste_heading_start_3102;
mod paste_heading_tail_3639_3100_3101;
mod paste_hook;
mod paste_out_of_cell_3725_3726;
mod paste_quote_heading_3650_3651;
mod replace_range;
mod replace_range_fuzz;
mod review_1422;
mod review_1687;
#[cfg(all(feature = "serde", feature = "markdown"))]
mod serialize;
mod set_block_type_clear_1227;
mod split_isolating_1232;
mod state;
mod table_commands_hole_safe;
mod table_commands_one_step;
mod table_commands_properties_1876;
mod table_delete_bounded_1874;
mod table_grid_bound;
#[cfg(feature = "markdown")]
mod table_ops_alignment_2210;
mod table_paste_repair_1847;
mod table_repair_fuzz_1847;
mod table_selection_1847;
mod textblock_data_attrs;
mod textblock_data_attrs_elements;
mod textblock_data_attrs_gestures;
mod textblock_data_attrs_paste;
mod textblock_data_attrs_split;
mod transform;
#[cfg(feature = "cost-counters")]
mod word_segment_cost_1613;
mod word_segments_938_939;

#[test]
fn every_file_is_a_module() {
    rinch_core::test_program::assert_every_file_is_a_module(".", 74);
}
