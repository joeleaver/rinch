//! Compile-fail tests: each `tests/ui/*.rs` must fail to build with exactly the
//! errors in its `.stderr` file. They pin the text of the macros' own errors.
//! Regenerate a `.stderr` after an intended message change with
//! `TRYBUILD=overwrite cargo test -p rinch-macros --test it compile_fail_ui`.

#[test]
fn compile_fail_ui() {
    trybuild::TestCases::new().compile_fail("tests/ui/*.rs");
}
