//! rinch-macros' integration tests: one program, one module per former test
//! file (`docs/internals/ci.md`, "One integration-test program per crate").
//! Several modules are compile tests: if the module compiles, its tests pass.

mod support;

mod compile_fail_ui;
mod component_memo_prop_lint_3303;
mod rsx_boolean_attrs;
mod rsx_braced_control_flow;
mod rsx_capture_clone;
mod rsx_capture_not_variables_3585;
mod rsx_captured_handle_branch;
mod rsx_compile;
mod rsx_component_attrs;
mod rsx_effect_own_reads_3047;
mod rsx_for_cache_scope_733;
mod rsx_for_in_branch_3126;
mod rsx_for_item_3127;
mod rsx_for_item_3127_corpus;
mod rsx_for_item_3127_followups;
mod rsx_for_keys;
mod rsx_handler_task_owner_3027;
mod rsx_handler_task_owner_3030;
mod rsx_hook_props_3387;
mod rsx_if_let_once_2105;
mod rsx_if_let_rebinding_2105;
mod rsx_match_arm_children;
mod rsx_nested_control_flow;
mod rsx_node_ref_1779;
mod rsx_quoted_attrs_1653;
mod rsx_reactive_component_isolation;
mod rsx_reactive_icon_718;
mod rsx_reactive_icon_718_shapes;
mod rsx_rerender_bindings_in_branch;
mod rsx_rerender_caller_bindings;
mod rsx_scroll_snap_events_3694;
mod rsx_style_prop;
mod rsx_svg_children_3274;
mod rsx_unused_bindings;
mod text_over_handed_children_1487;

/// Every file under `tests/it/` is reached by a `mod` line: cargo would skip
/// one that is not, without a word.
#[test]
fn every_file_is_a_module() {
    rinch_core::test_program::assert_every_file_is_a_module(env!("CARGO_MANIFEST_DIR"), 35);
}
