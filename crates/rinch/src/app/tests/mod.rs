//! The app's unit tests, one module per behaviour, and what they share.
//!
//! Each module is compiled only under `cfg(test)` (this module's own gate);
//! a module that also needs a feature or the software shell says so on its
//! declaration. A test module's `use super::*;` reaches the app module's
//! items through the glob below, and its sibling test modules by name.

use super::*;

/// Serializes the tests that install a timer backend
/// ([`rinch_core::set_timer_backend`] writes a process-global static).
pub(crate) fn timer_backend_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(any(feature = "windowing", feature = "android"))]
mod android_frame_clock_tests;
#[cfg(software_shell)]
mod animation_clock_tests;
#[cfg(software_shell)]
mod animation_policy_tests;
mod animation_theme_change_tests;
mod app_key_1784_tests;
mod backdrop_any_button_1093_tests;
#[cfg(software_shell)]
mod background_animation_component_tests;
#[cfg(software_shell)]
mod background_blend_damage_2221_tests;
#[cfg(software_shell)]
mod background_tile_phase_tests;
mod bare_text_field_2585_tests;
#[cfg(feature = "gpu-renderer")]
mod base_fallback_3929_tests;
mod batched_handler_focus_tests;
mod blink_and_click_focus_tests;
#[cfg(any(feature = "gpu-renderer", feature = "android-gpu", feature = "embed"))]
mod build_scene_consume_tests;
#[cfg(all(software_shell, feature = "windowing"))]
mod caret_visibility_paint_tests;
mod click_context_bounds_tests;
mod click_link_tests;
mod click_viewport_tests;
mod color_input_dismiss_465_tests;
#[cfg(feature = "windowing")]
mod component_attrs_433_tests;
mod component_backdrop_in_transform_1372_tests;
mod component_class_717_tests;
mod component_focus_ring_3739_tests;
mod component_prop_707_tests;
mod component_radius_tests;
#[cfg(software_shell)]
mod contents_1038_damage_scroll_tests;
mod contents_scroll_396_tests;
mod contents_stacking_1038_tests;
mod context_menu_viewport_1761_tests;
mod css_hook_1339_tests;
mod css_hook_760_tests;
mod css_hook_778_tests;
mod css_hook_936_tests;
#[cfg(software_shell)]
mod damage_clip_chain_tests;
#[cfg(software_shell)]
mod damage_position_change_961_tests;
#[cfg(feature = "debug")]
mod debug_drop_files_1806_tests;
#[cfg(feature = "debug")]
mod debug_key_press_menu_shortcut_533_tests;
#[cfg(feature = "debug")]
mod debug_key_release_485_tests;
#[cfg(feature = "debug")]
mod debug_keycode_mapping_tests;
#[cfg(feature = "debug")]
mod debug_pointer_modifiers_tests;
#[cfg(feature = "debug")]
mod debug_scroll_401_tests;
#[cfg(feature = "debug")]
mod debug_text_geometry_units_tests;
mod decorative_pseudo_773_tests;
#[cfg(software_shell)]
mod detach_damage_966_tests;
mod device_pixel_ratio_tests;
mod devtools_keys_2689_tests;
mod dir_auto_field_2272_tests;
mod disabled_click_3772_tests;
mod disabled_input_tests;
mod display_props_2207_tests;
mod dnd_teardown_tests;
mod drag_auto_scroll_tests;
#[cfg(software_shell)]
mod drag_ghost_dirty_region_tests;
#[cfg(software_shell)]
mod drag_ghost_pixmap_3065_tests;
mod draggable_user_select_2247_tests;
mod drawer_open_animation_tests;
mod drawer_scroll_overflow_tests;
#[cfg(feature = "windowing")]
mod dropdown_focus_leave_799_tests;
mod dropdown_viewport_1764_tests;
#[cfg(feature = "windowing")]
mod editor_blur_tests;
#[cfg(feature = "windowing")]
mod editor_caret_affinity_tests;
#[cfg(feature = "windowing")]
mod editor_caret_content_area_tests;
#[cfg(feature = "windowing")]
mod editor_code_newline_2993_tests;
#[cfg(feature = "windowing")]
mod editor_composition_end_tests;
#[cfg(feature = "windowing")]
mod editor_decoration_tests;
mod editor_enter_scroll_tests;
#[cfg(feature = "windowing")]
mod editor_file_drop_caret_1649_tests;
#[cfg(feature = "windowing")]
mod editor_focus_and_reveal_tests;
#[cfg(feature = "windowing")]
mod editor_generated_content_891_tests;
#[cfg(feature = "windowing")]
mod editor_hanging_space_caret_1041_tests;
#[cfg(feature = "windowing")]
mod editor_home_end_image_1116_tests;
#[cfg(feature = "windowing")]
mod editor_host_keymap_3062_tests;
#[cfg(feature = "windowing")]
mod editor_image_drop_review_tests;
#[cfg(feature = "windowing")]
mod editor_image_drop_tests;
#[cfg(feature = "windowing")]
mod editor_image_hover_tests;
#[cfg(all(feature = "windowing", feature = "clipboard"))]
mod editor_image_input_tests;
#[cfg(feature = "windowing")]
mod editor_inline_leaf_tests;
#[cfg(feature = "windowing")]
mod editor_line_edge_scrolled_tests;
#[cfg(feature = "windowing")]
mod editor_line_separator_caret_tests;
#[cfg(feature = "windowing")]
mod editor_link_tab_1127_tests;
#[cfg(feature = "windowing")]
mod editor_link_tests;
#[cfg(feature = "windowing")]
mod editor_list_item_space_tests;
#[cfg(feature = "windowing")]
mod editor_list_item_wrap_tests;
#[cfg(all(software_shell, feature = "windowing"))]
mod editor_long_document_tests;
#[cfg(feature = "windowing")]
mod editor_margin_anchors_1677_tests;
#[cfg(feature = "windowing")]
mod editor_mark_edge_caret_1426_tests;
#[cfg(feature = "windowing")]
mod editor_node_decoration_tests;
#[cfg(feature = "windowing")]
mod editor_node_view_image_tests;
#[cfg(feature = "windowing")]
mod editor_node_view_tests;
#[cfg(feature = "windowing")]
mod editor_padded_textblock_1667_tests;
mod editor_page_keys_2020_tests;
#[cfg(feature = "windowing")]
mod editor_popup_hooks_tests;
#[cfg(feature = "windowing")]
mod editor_programmatic_selection_tests;
#[cfg(feature = "windowing")]
mod editor_read_only_tab_833_tests;
#[cfg(feature = "windowing")]
mod editor_read_only_tests;
#[cfg(feature = "windowing")]
mod editor_registry_reissued_id_1498_tests;
mod editor_scroll_gate_tests;
#[cfg(all(feature = "windowing", software_shell))]
mod editor_selection_highlight_2666_tests;
#[cfg(feature = "windowing")]
mod editor_selection_seam_tests;
#[cfg(feature = "windowing")]
mod editor_shared_mark_wrappers_1833_tests;
#[cfg(feature = "windowing")]
mod editor_spellcheck_tests;
#[cfg(feature = "windowing")]
mod editor_tab_2210_tests;
#[cfg(feature = "windowing")]
mod editor_tab_caret_tests;
#[cfg(feature = "windowing")]
mod editor_tab_stop_3470_tests;
#[cfg(feature = "windowing")]
mod editor_table_keys_1847_tests;
mod editor_table_span_1182_tests;
#[cfg(feature = "windowing")]
mod editor_th_align_2210_tests;
mod editor_virtualized_caret_scroll_845_tests;
#[cfg(feature = "windowing")]
mod editor_word_delete_tests;
#[cfg(feature = "windowing")]
mod editor_wrapped_selection_tests;
mod element_key_1678_tests;
mod element_wheel_tests;
mod field_label_2034_tests;
#[cfg(software_shell)]
mod field_select_3255_tests;
mod file_drop_click_context_1650_tests;
#[cfg(feature = "windowing")]
mod files_drop_1771_tests;
mod focus_events_2731_tests;
mod focus_lifecycle_tests;
mod focus_options_key_consumer_3767_tests;
mod focus_registry_reissued_id_1490_tests;
mod focus_visible_live_3749_3750_tests;
mod focus_visible_text_fields_3758_tests;
mod font_scan_2467_tests;
mod font_tests;
mod form_text_click_320_tests;
mod frozen_component_box_tests;
#[cfg(feature = "gpu-renderer")]
mod game_viewport_base_layer_1866_tests;
#[cfg(all(software_shell, feature = "windowing"))]
mod game_viewport_inline_tests;
#[cfg(software_shell)]
mod glyph_ink_damage_tests;
#[cfg(all(software_shell, feature = "gpu-renderer"))]
pub(crate) mod gpu_bump_overflow_2071_tests;
#[cfg(all(software_shell, feature = "gpu-renderer"))]
mod gpu_bump_sizes_2466_tests;
#[cfg(all(software_shell, feature = "gpu-renderer"))]
mod gpu_clip_groups_1645_tests;
#[cfg(all(software_shell, feature = "gpu-renderer"))]
mod gpu_composited_frame_2215_tests;
#[cfg(all(software_shell, feature = "gpu-renderer"))]
mod gpu_drag_ghost_damage_tests;
#[cfg(all(software_shell, feature = "gpu-renderer"))]
mod gpu_encoder_pool_2688_tests;
#[cfg(all(software_shell, feature = "gpu-renderer"))]
mod gpu_hidden_subtree_cull_2137_tests;
#[cfg(all(software_shell, feature = "gpu-renderer"))]
mod gpu_list_marker_clip_1356_tests;
#[cfg(all(software_shell, feature = "gpu-renderer"))]
pub(crate) mod gpu_partial_frame_1718_tests;
#[cfg(all(software_shell, feature = "gpu-renderer"))]
mod gpu_partial_target_idle_3334_tests;
#[cfg(all(software_shell, feature = "gpu-renderer"))]
mod gpu_present_pacing_2669_tests;
#[cfg(all(software_shell, feature = "gpu-renderer"))]
mod gpu_text_aa_2286_tests;
mod graph_canvas_wheel_tests;
mod grapheme_hit_1684_tests;
mod hidden_animation_frames_tests;
mod hidden_box_hit_tests;
#[cfg(software_shell)]
mod hidden_subtree_cull_2137_tests;
mod hidpi_pointer_tests;
mod horizontal_scrollbar_tests;
mod html_view_clip_tests;
mod html_view_isolation_2357_tests;
mod html_view_overflow_3202_tests;
mod html_view_swap_2636_tests;
mod html_view_tests;
mod ime_change_tests;
#[cfg(feature = "windowing")]
mod img_error_2202_tests;
mod implicit_focus_tests;
mod inline_draggable_2233_tests;
mod inline_drop_target_2246_tests;
#[cfg(software_shell)]
mod inline_hover_2648_tests;
#[cfg(software_shell)]
mod inline_ink_damage_1815_tests;
#[cfg(all(software_shell, feature = "windowing", target_os = "linux"))]
mod inline_menu_spacer_529_tests;
mod inline_tab_stops_2963_tests;
mod input_caret_hit_tests;
mod input_commit_tests;
#[cfg(software_shell)]
mod input_direction_2939_tests;
#[cfg(software_shell)]
mod input_horizontal_scroll_1721_tests;
mod input_ime_tests;
#[cfg(feature = "clipboard")]
mod input_paste_async_tests;
#[cfg(feature = "windowing")]
mod input_region_tests;
#[cfg(software_shell)]
mod input_value_sanitization_1554_tests;
mod kept_raster_2719_tests;
mod key_down_unused_3062_tests;
mod key_down_unused_review_3072_tests;
mod key_event_data_tests;
#[cfg(feature = "windowing")]
mod key_order_3062_tests;
mod key_repeat_tests;
mod key_up_redraw_486_tests;
#[cfg(feature = "windowing")]
mod keyboard_context_menu_3342_tests;
#[cfg(feature = "windowing")]
mod keyboard_inset_tests;
mod label_activation_866_tests;
mod late_children_716_tests;
#[cfg(feature = "windowing")]
mod late_font_2749_tests;
mod layout_notification_tests;
#[cfg(feature = "components")]
mod lazy_component_sheets_3315_tests;
mod list_component_marker_725_tests;
#[cfg(feature = "debug")]
mod mcp_text_geometry_1136_tests;
#[cfg(feature = "windowing")]
mod menu_chord_owner_tests;
#[cfg(feature = "windowing")]
mod menu_chord_text_focus_1169_tests;
mod menu_sub_2214_tests;
mod missed_release_1028_tests;
mod missed_release_381_tests;
mod missed_release_os_381_tests;
mod modal_footer_tests;
mod modal_tall_content_tests;
mod mouse_up_button_1087_tests;
#[cfg(software_shell)]
mod named_damage_tests;
mod native_select_button_1111_tests;
mod no_write_handler_234_tests;
mod node_ime_tests;
#[cfg(feature = "windowing")]
mod nofocus_tests;
mod number_input_stepper_focus_1324_tests;
mod numeric_input_3714_tests;
mod oncontextmenu_viewport_tests;
#[cfg(software_shell)]
mod overflow_damage_1395_tests;
mod overlay_animation_audit_tests;
mod overlay_dismiss_tests;
mod overlay_focus_tests;
mod overlay_opacity_tests;
mod overlay_scroll_lock_tests;
mod overlay_z_index_tests;
mod padded_scroll_overflow_769_tests;
#[cfg(any(feature = "windowing", feature = "android"))]
mod paused_animation_frames_tests;
mod pending_image_tests;
#[cfg(software_shell)]
pub(crate) mod perf_expect;
#[cfg(all(software_shell, feature = "windowing"))]
mod perf_regression_editor_tests;
#[cfg(software_shell)]
mod perf_regression_tests;
#[cfg(software_shell)]
mod perf_regression_text_tests;
#[cfg(software_shell)]
mod perf_stats_tests;
mod placed_scroll_3631_tests;
mod placed_scroll_3652_tests;
mod placed_scroll_3684_tests;
mod pointer_cancel_tests;
mod pointer_lock_2092_tests;
mod popover_dropdown_transform_hit_test_tests;
#[cfg(software_shell)]
mod popover_light_dismiss_2168_tests;
#[cfg(software_shell)]
mod popover_replace_3662_tests;
#[cfg(software_shell)]
mod popover_select_2149_tests;
#[cfg(software_shell)]
mod popover_widen_3743_tests;
mod popup_backdrop_hit_tests;
mod range_pointer_3730_tests;
#[cfg(feature = "windowing")]
mod rebuilt_draggable_tests;
#[cfg(all(software_shell, feature = "windowing"))]
mod rehover_2766_tests;
#[cfg(feature = "windowing")]
mod release_click_target_tests;
#[cfg(feature = "windowing")]
mod release_focus_tests;
#[cfg(feature = "windowing")]
mod render_surface_pacing_1768_tests;
#[cfg(software_shell)]
mod repaint_old_rect_tests;
#[cfg(software_shell)]
mod resize_vs_scrollbar_tests;
mod review2_1514_tests;
#[cfg(feature = "windowing")]
mod review_1429_pimble_tests;
#[cfg(feature = "windowing")]
mod review_1481_probe_tests;
#[cfg(software_shell)]
mod review_1494_tests;
mod review_1514_tests;
mod review_1589_tests;
mod review_1601_tests;
#[cfg(feature = "windowing")]
mod review_1670_tests;
mod review_1687_tests;
#[cfg(feature = "windowing")]
mod review_1699_app_probe_tests;
mod right_press_click_1093_tests;
mod right_press_focus_452_review_tests;
mod right_press_focus_452_tests;
mod rsx_onsubmit_1590_tests;
mod rtl_scroll_2546_tests;
#[cfg(feature = "windowing")]
mod runtime_popup_822_tests;
#[cfg(software_shell)]
mod screenshot_capture_tests;
mod scroll_curve_tests;
mod scroll_device_snap_1543_tests;
mod scroll_into_view_event_tests;
mod scroll_into_view_nested_842_tests;
mod scroll_into_view_review_2014_tests;
mod scroll_into_view_tests;
mod scroll_padding_tests;
#[cfg(software_shell)]
mod scroll_range_3928_tests;
mod scroll_request_no_write_1145_tests;
#[cfg(feature = "windowing")]
mod scroll_snap_events_tests;
#[cfg(feature = "windowing")]
mod scroll_snap_fixture;
#[cfg(feature = "windowing")]
mod scroll_snap_gesture_end_tests;
#[cfg(feature = "windowing")]
mod scroll_snap_keys_tests;
#[cfg(feature = "windowing")]
mod scroll_snap_wheel_tests;
mod scrollbar_corner_444_tests;
#[cfg(software_shell)]
mod scrollbar_drag_pixel_tests;
mod scrollbar_over_draggable_tests;
mod scrollbar_over_editor_tests;
mod scrollbar_over_hoisted_1717_tests;
mod scrollbar_over_stacking_child_tests;
#[cfg(software_shell)]
mod scrollbar_range_damage_tests;
mod scrollbar_thumb_press_443_tests;
#[cfg(feature = "windowing")]
mod second_finger_tests;
mod select_dismiss_press_3457_tests;
mod select_keyboard_434_tests;
mod select_popup_empty_option_1155_tests;
mod select_popup_width_tests;
mod select_value_order_757_tests;
#[cfg(software_shell)]
mod selection_highlight_damage_1106_tests;
mod selection_key_order_3347_tests;
#[cfg(all(feature = "windowing", feature = "clipboard"))]
mod selection_owner_3985_tests;
mod shared_hit_tests;
mod single_line_insert_824_tests;
mod slider_direction_3735_tests;
mod slider_keys_3667_tests;
mod slider_overflow_tests;
#[cfg(feature = "windowing")]
mod smooth_wheel_2287_tests;
#[cfg(feature = "windowing")]
mod sortable_2091_tests;
#[cfg(feature = "windowing")]
mod sortable_2154_tests;
#[cfg(feature = "windowing")]
mod sortable_slot_tests;
#[cfg(feature = "windowing")]
mod spellcheck_menu_tests;
mod spellcheck_tests;
#[cfg(software_shell)]
mod stacking_flip_damage_1384_review_tests;
#[cfg(software_shell)]
mod stacking_flip_damage_1384_tests;
mod stepper_state_709_tests;
mod stepper_window_2195_tests;
mod surface_bind_element_2219_tests;
mod surface_key_fallthrough_tests;
#[cfg(feature = "windowing")]
mod surface_pointer_tests;
#[cfg(feature = "windowing")]
mod surface_release_3951_tests;
mod tab_focus_tests;
mod tab_order_tests;
mod text_action_word_tests;
mod text_context_menu_tests;
#[cfg(feature = "windowing")]
mod text_keymap_951_tests;
mod text_selection_2256_tests;
mod text_selection_across_tests;
mod text_selection_chrome_tests;
mod text_selection_copy_boxes_tests;
mod text_selection_copy_gesture_tests;
mod text_selection_copy_tests;
mod text_selection_gestures_tests;
mod text_selection_keys_tests;
mod text_selection_leaf_tests;
mod text_selection_range_552_tests;
mod text_selection_user_select_tests;
mod textarea_autosize_3203_tests;
mod textarea_home_end_tests;
mod textarea_line_bounds_3264_tests;
mod textarea_max_rows_tests;
mod textarea_newline_tests;
#[cfg(software_shell)]
mod textarea_scroll_827_tests;
mod textarea_text_child_tests;
mod textarea_vertical_arrow_tests;
#[cfg(feature = "theme")]
mod theme_only_change_1144_tests;
#[cfg(software_shell)]
mod title_tooltip_tests;
mod transform_aware_walk_tests;
#[cfg(software_shell)]
mod transition_pacing_tests;
mod trap_focus_tests;
mod tree_drop_tests;
mod tree_key_fix_1601_tests;
mod tree_key_tests;
mod tree_multiselect_tests;
mod tree_row_lists_tests;
mod tree_virtual_tests;
mod ua_block_defaults_components_tests;
#[cfg(software_shell)]
mod video_inline_dirty_region_tests;
#[cfg(all(software_shell, feature = "windowing"))]
mod viewport_frames_1387_tests;
#[cfg(all(software_shell, feature = "windowing"))]
mod viewport_inputs_349_more_tests;
#[cfg(all(software_shell, feature = "windowing"))]
mod viewport_inputs_349_tests;
#[cfg(all(software_shell, feature = "windowing"))]
mod viewport_ready_348_tests;
mod viewport_relayout_tests;
mod virtual_list_height_4009_tests;
#[cfg(software_shell)]
mod visibility_hidden_overlay_paint_tests;
mod wheel_scroll_chaining_tests;
mod wheel_scroll_dispatch_tests;
mod window_facts_1770_tests;
#[cfg(feature = "windowing")]
mod window_surfaces_3c_tests;
#[cfg(feature = "windowing")]
mod zero_box_overlay_1696_tests;

#[cfg(feature = "windowing")]
mod touch_selection_tests;
#[cfg(feature = "windowing")]
mod typing_tests;
#[cfg(feature = "gpu-renderer")]
mod viewport_erase_while_slicing_3927_tests;
