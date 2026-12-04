//! For a test that re-runs one test of this program in a child process.

/// The name libtest knows the test `test` of the module `module_path` by,
/// for an `--exact` filter: the module's path without the crate's own name
/// (`it::tree_check_hook_tests` and `x` give `tree_check_hook_tests::x`).
/// Pass `module_path!()`, so the name follows the module wherever it moves.
pub fn test_name(module_path: &str, test: &str) -> String {
    let (_crate, module) = module_path
        .split_once("::")
        .expect("a test module below the crate root");
    format!("{module}::{test}")
}

#[test]
fn a_test_is_named_by_its_module_path_below_the_crate() {
    assert_eq!(test_name(module_path!(), "x"), "support::child::x");
    assert_eq!(test_name("it::a::b", "t"), "a::b::t");
}
