//! rinch-components' integration tests: one program, one module per former
//! test file (`docs/internals/ci.md`, "One integration-test program per
//! crate"). Every test renders onto a document of its own, so the modules
//! share nothing but the process.

mod common;

mod alert_badge_progress_2200;
mod autocomplete_prop_3028;
mod backdrop_any_button_1093;
mod borderless_window_2196;
mod button_loading_1334;
mod checkbox_disabled_3683;
mod chrome_glyphs_2208;
mod class_prop_717;
mod color_input_dismiss_465;
mod color_input_dropdown_sync;
mod color_input_props;
mod color_picker_emitting_window;
mod color_picker_external_apply;
mod color_picker_hex_typing;
mod display_props_2207;
mod field_label_for_2034;
mod hidden_input_containing_block;
mod inputmode_onsubmit_3048;
mod late_children_716;
mod list_in_branch_732;
mod loader_and_labels_2205;
mod media_props_2202;
mod nav_components_2192_2193_2194;
mod no_dead_props;
mod number_input_uncontrolled_steppers;
mod number_input_value_fn;
mod prop_wiring_474;
mod prop_wiring_707;
mod select_empty_value_3132;
mod select_keyboard_434;
mod slider_2185;
mod sortable_2093;
mod sortable_keyboard_3062;
mod spellcheck_prop_2862;
mod stepper_click_737;
mod stepper_content_2195;
mod stepper_cost_748;
mod stepper_icon_release;
mod stepper_moved_step_1428;
mod stepper_record_growth_1447;
mod stepper_state_709;
mod stepper_text_over_children_1440;
mod textarea_autosize_3203;
mod textarea_max_rows_715;
mod tree_virtual;
mod value_fn_echo_238;

/// Every file under `tests/it/` is reached by a `mod` line: cargo would skip
/// one that is not, without a word.
#[test]
fn every_file_is_a_module() {
    rinch_core::test_program::assert_every_file_is_a_module(env!("CARGO_MANIFEST_DIR"), 43);
}
