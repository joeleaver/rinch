//! The integration tests of `rinch-editable`: one program, one module per
//! former test file. Each top-level `tests/*.rs` used to be a program of its
//! own, statically linking the whole dependency tree. Run one module with
//! `cargo test -p rinch-editable --test it -- <module>::`.
//!
//! The tests run in parallel threads of this one process: a module may not
//! assume it is alone in it. A file under `tests/it/` that no `mod` line
//! reaches is never compiled; `every_file_is_a_module` below fails on one.

mod support;

mod grapheme_1684;
mod review_1687;
mod word_motion_1619;

#[test]
fn every_file_is_a_module() {
    support::program_modules::assert_every_file_is_a_module(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/it"),
        6,
    );
}
