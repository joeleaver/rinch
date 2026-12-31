//! The integration tests of `rinch-editor-collab`: one program, one module per
//! former test file. Each top-level `tests/*.rs` used to be a program of its
//! own, statically linking the whole dependency tree, so one change to a
//! low-level crate relinked dozens of near-identical executables. Run one
//! module with `cargo test -p rinch-editor-collab --test it -- <module>::`.
//!
//! The tests run in parallel threads of this one process: a module may not
//! assume it is alone in it (process-wide state such as the panic hook goes
//! through `support`). A file under `tests/it/` that no `mod` line reaches is
//! never compiled; `every_file_is_a_module` below fails on one.

mod support;

mod any_depth_3640;
mod app_marks_3892;
mod atom_attr_merge;
mod atom_identity_differential;
mod atom_identity_identical_pictures;
mod blockquote;
mod code_block_newline_2993;
mod code_block_retype_1227;
mod collab;
mod concurrent_depth_3499;
mod depth_3475;
mod embed;
mod forbidden_content_3988;
mod fuzz;
mod image_attrs;
mod int_attr_range_3335;
mod marks_and_pastes_3950_3725;
mod one_block_value_match;
mod parked;
mod poison;
mod projection_cost;
mod remote_attr_steps;
mod remote_caret;
mod replace_all_2526;
mod review3_1595_plain;
mod review4_1595_plain;
mod review_1422_collab;
mod scope_recovery;
mod skip_1926;
mod sticky;
mod table;
mod table_cell_path_1241;
mod textblock_data_attrs;
mod two_place_edit_1885;
mod typed_once_1850;
mod undo_among_peers_1249;

#[test]
fn every_file_is_a_module() {
    rinch_core::test_program::assert_every_file_is_a_module(".", 38);
}
