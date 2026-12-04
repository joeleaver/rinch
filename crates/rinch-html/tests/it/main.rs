//! The integration tests of `rinch-html`: one program, one module per former
//! test file. Each top-level `tests/*.rs` used to be a program of its own,
//! statically linking the whole dependency tree. Run one module with
//! `cargo test -p rinch-html --test it -- <module>::`.
//!
//! The tests run in parallel threads of this one process: a module may not
//! assume it is alone in it. A file under `tests/it/` that no `mod` line
//! reaches is never compiled; `every_file_is_a_module` below fails on one.
//! The fixtures stay in `tests/fixtures/`.

mod support;

mod allow;
mod clean;
mod review_2213;
mod user_sheet;
mod user_sheet_view;

#[test]
fn every_file_is_a_module() {
    support::program_modules::assert_every_file_is_a_module(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/it"),
        8,
    );
}
