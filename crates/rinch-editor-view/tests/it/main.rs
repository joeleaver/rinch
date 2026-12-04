//! The integration tests of `rinch-editor-view`: one program, one module per
//! former test file. Each top-level `tests/*.rs` used to be a program of its
//! own, statically linking the whole dependency tree, so one change to a
//! low-level crate relinked dozens of near-identical executables. Run one
//! module with `cargo test -p rinch-editor-view --test it -- <module>::`.
//!
//! The tests run in parallel threads of this one process: a module may not
//! assume it is alone in it (process-wide state such as the panic hook goes
//! through `support`). A file under `tests/it/` that no `mod` line reaches is
//! never compiled; `every_file_is_a_module` below fails on one.
//!
//! The `collaboration` modules run on `landing.yml`'s `feature-gated-2` line.
//! `node_decorations_alloc` installs this program's `#[global_allocator]`; it
//! counts each thread's allocations apart, so a test sees only its own.

mod support;

mod add_plugin;
mod can_run_dry_run_834;
#[cfg(feature = "collaboration")]
mod collab_oversized_table;
#[cfg(feature = "collaboration")]
mod colspan_cap_collab_guest;
mod colspan_cap_on_load;
mod editor_in_branch_732;
mod history_time_940;
mod html_reader_review2_1411;
mod html_reader_review3_1411;
mod html_reader_total_1397;
mod image_input;
#[cfg(feature = "collaboration")]
mod incremental_fresh_handles_1833;
#[cfg(feature = "collaboration")]
mod inline_decoration_848_collab;
mod inline_decoration_bench;
mod node_decorations;
mod node_decorations_alloc;
mod node_view_paste;
mod node_views;
mod node_views_images;
mod paste_data_attrs;
mod paste_fit_1382;
mod paste_google_docs_3096;
mod paste_hook;
#[cfg(feature = "collaboration")]
mod review2_1575;
#[cfg(feature = "collaboration")]
mod review2_1595;
#[cfg(feature = "collaboration")]
mod review3_1575;
#[cfg(feature = "collaboration")]
mod review3_1595;
#[cfg(feature = "collaboration")]
mod review4_1595;
mod review_1394_defects;
mod review_1422_view;
mod review_1433;
mod review_1575_node_views;
#[cfg(feature = "collaboration")]
mod review_1595;
#[cfg(feature = "collaboration")]
mod rv6_collab_freeze;
mod table_commands_over_holes;
mod table_keyboard_1847;
mod task_list_paste_1365;

#[test]
fn every_file_is_a_module() {
    support::program_modules::assert_every_file_is_a_module(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/it"),
        40,
    );
}
