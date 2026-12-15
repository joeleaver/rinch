//! Platform-agnostic application logic.
//!
//! `RinchApp` holds the reactive document, scene graph, cursor state, devtools,
//! and all input-handling logic that is independent of the windowing backend.
//! The desktop shell (winit + wgpu) translates native events into
//! [`PlatformEvent`]s, feeds them to `RinchApp`, and processes the returned
//! [`AppAction`]s.

#[cfg(test)]
mod animation_theme_change_tests;
#[cfg(test)]
mod backdrop_any_button_1093_tests;
#[cfg(all(test, software_shell))]
mod background_animation_component_tests;
#[cfg(all(test, software_shell))]
mod background_blend_damage_2221_tests;
#[cfg(all(test, software_shell))]
mod background_tile_phase_tests;
#[cfg(test)]
mod batched_handler_focus_tests;
#[cfg(test)]
mod blink_and_click_focus_tests;
#[cfg(all(
    test,
    any(feature = "gpu-renderer", feature = "android-gpu", feature = "embed")
))]
mod build_scene_consume_tests;
#[cfg(all(test, software_shell, feature = "windowing"))]
mod caret_visibility_paint_tests;
mod click_handling;
#[cfg(test)]
mod color_input_dismiss_465_tests;
#[cfg(test)]
mod component_backdrop_in_transform_1372_tests;
#[cfg(test)]
mod context_menu_viewport_1761_tests;
mod dblclick;
#[cfg(test)]
mod dropdown_viewport_1764_tests;
mod field_select;
#[cfg(all(test, software_shell))]
mod field_select_3255_tests;
#[cfg(test)]
mod kept_raster_2719_tests;
#[cfg(test)]
mod menu_sub_2214_tests;
#[cfg(test)]
mod review_1589_tests;
#[cfg(test)]
mod review_1601_tests;
mod scroll_into_view;
#[cfg(all(test, feature = "windowing"))]
mod sortable_2091_tests;
#[cfg(all(test, feature = "windowing"))]
mod sortable_2154_tests;
#[cfg(all(test, feature = "windowing"))]
mod sortable_slot_tests;
#[cfg(test)]
mod tree_drop_tests;
#[cfg(test)]
mod tree_key_fix_1601_tests;
#[cfg(test)]
mod tree_key_tests;
#[cfg(test)]
mod tree_multiselect_tests;
#[cfg(test)]
mod tree_row_lists_tests;
#[cfg(test)]
mod tree_virtual_tests;

/// Serializes the tests that install a timer backend
/// ([`rinch_core::set_timer_backend`] writes a process-global static).
#[cfg(test)]
pub(crate) fn timer_backend_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
mod color_scheme;
#[cfg(all(test, feature = "windowing"))]
mod component_attrs_433_tests;
#[cfg(test)]
mod component_class_717_tests;
#[cfg(test)]
mod component_prop_707_tests;
#[cfg(test)]
mod component_radius_tests;
#[cfg(all(test, software_shell))]
mod contents_1038_damage_scroll_tests;
#[cfg(test)]
mod contents_scroll_396_tests;
#[cfg(test)]
mod contents_stacking_1038_tests;
#[cfg(test)]
mod css_hook_1339_tests;
#[cfg(test)]
mod css_hook_760_tests;
#[cfg(test)]
mod css_hook_778_tests;
#[cfg(test)]
mod css_hook_936_tests;
#[cfg(all(test, software_shell))]
mod damage_clip_chain_tests;
#[cfg(all(test, software_shell))]
mod damage_position_change_961_tests;
#[cfg(feature = "debug")]
mod debug_commands;
#[cfg(test)]
mod decorative_pseudo_773_tests;
mod deferred_work;
#[cfg(all(test, software_shell))]
mod detach_damage_966_tests;
mod devtools_keys;
#[cfg(test)]
mod devtools_keys_2689_tests;
#[cfg(all(test, software_shell))]
mod drag_ghost_pixmap_3065_tests;
#[cfg(software_shell)]
mod drag_ghost_software;
#[cfg(all(test, feature = "windowing"))]
mod img_error_2202_tests;
#[cfg(test)]
mod key_down_unused_3062_tests;
#[cfg(test)]
mod key_down_unused_review_3072_tests;
#[cfg(software_shell)]
pub(crate) mod pixels_log;
#[cfg(software_shell)]
mod software_frame;
mod spellcheck;
#[cfg(test)]
mod spellcheck_tests;
// Keys by W3C name, for the two callers that synthesize keystrokes: the
// debug interface and the public test harness (#2553).
#[cfg(any(feature = "debug", all(feature = "testing", feature = "windowing")))]
pub(crate) mod key_names;
#[cfg(all(test, feature = "debug"))]
mod mcp_text_geometry_1136_tests;
mod text_keymap;
#[cfg(all(test, feature = "windowing"))]
mod text_keymap_951_tests;
pub(crate) use text_keymap::{TextKeyAction, TextKeymap, TextMotion, text_key_action};
#[cfg(test)]
mod app_key_1784_tests;
#[cfg(test)]
mod bare_text_field_2585_tests;
#[cfg(test)]
mod click_link_tests;
mod content_size;
#[cfg(test)]
mod device_pixel_ratio_tests;
#[cfg(test)]
mod dir_auto_field_2272_tests;
#[cfg(test)]
mod disabled_input_tests;
#[cfg(test)]
mod dnd_teardown_tests;
#[cfg(test)]
mod drag_auto_scroll_tests;
#[cfg(test)]
mod draggable_user_select_2247_tests;
#[cfg(test)]
mod drawer_open_animation_tests;
#[cfg(test)]
mod drawer_scroll_overflow_tests;
#[cfg(all(test, feature = "windowing"))]
mod dropdown_focus_leave_799_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_blur_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_caret_affinity_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_caret_content_area_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_code_newline_2993_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_decoration_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_file_drop_caret_1649_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_focus_and_reveal_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_generated_content_891_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_hanging_space_caret_1041_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_home_end_image_1116_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_host_keymap_3062_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_image_drop_review_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_image_drop_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_image_hover_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_inline_leaf_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_line_edge_scrolled_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_line_separator_caret_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_link_tab_1127_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_link_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_list_item_space_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_list_item_wrap_tests;
#[cfg(all(test, software_shell, feature = "windowing"))]
mod editor_long_document_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_margin_anchors_1677_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_mark_edge_caret_1426_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_node_decoration_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_node_view_image_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_node_view_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_padded_textblock_1667_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_popup_hooks_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_programmatic_selection_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_read_only_tab_833_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_read_only_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_registry_reissued_id_1498_tests;
#[cfg(all(test, feature = "windowing", software_shell))]
mod editor_selection_highlight_2666_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_selection_seam_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_shared_mark_wrappers_1833_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_spellcheck_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_tab_2210_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_tab_caret_tests;
mod editor_tab_stop;
#[cfg(all(test, feature = "windowing"))]
mod editor_tab_stop_3470_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_table_keys_1847_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_th_align_2210_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_word_delete_tests;
#[cfg(all(test, feature = "windowing"))]
mod editor_wrapped_selection_tests;
#[cfg(test)]
mod element_key_1678_tests;
#[cfg(test)]
mod element_wheel_tests;
mod event_dispatch;
#[cfg(test)]
mod field_label_2034_tests;
#[cfg(test)]
mod file_drop_click_context_1650_tests;
#[cfg(all(test, feature = "windowing"))]
mod files_drop_1771_tests;
mod focus;
#[cfg(test)]
mod focus_events_2731_tests;
#[cfg(test)]
mod focus_lifecycle_tests;
mod focus_modality;
#[cfg(test)]
mod focus_registry_reissued_id_1490_tests;
#[cfg(test)]
mod font_scan_2467_tests;
#[cfg(test)]
mod font_tests;
#[cfg(test)]
mod frozen_component_box_tests;
#[cfg(all(test, feature = "gpu-renderer"))]
mod game_viewport_base_layer_1866_tests;
#[cfg(all(test, software_shell, feature = "windowing"))]
mod game_viewport_inline_tests;
#[cfg(all(test, software_shell))]
mod glyph_ink_damage_tests;
#[cfg(all(test, software_shell, feature = "gpu-renderer"))]
pub(crate) mod gpu_bump_overflow_2071_tests;
#[cfg(all(test, software_shell, feature = "gpu-renderer"))]
mod gpu_bump_sizes_2466_tests;
#[cfg(all(test, software_shell, feature = "gpu-renderer"))]
mod gpu_clip_groups_1645_tests;
#[cfg(all(test, software_shell, feature = "gpu-renderer"))]
mod gpu_composited_frame_2215_tests;
#[cfg(all(test, software_shell, feature = "gpu-renderer"))]
mod gpu_drag_ghost_damage_tests;
#[cfg(all(test, software_shell, feature = "gpu-renderer"))]
mod gpu_encoder_pool_2688_tests;
#[cfg(all(test, software_shell, feature = "gpu-renderer"))]
mod gpu_hidden_subtree_cull_2137_tests;
#[cfg(all(test, software_shell, feature = "gpu-renderer"))]
mod gpu_list_marker_clip_1356_tests;
#[cfg(all(test, software_shell, feature = "gpu-renderer"))]
pub(crate) mod gpu_partial_frame_1718_tests;
#[cfg(all(test, software_shell, feature = "gpu-renderer"))]
mod gpu_partial_target_idle_3334_tests;
#[cfg(all(test, software_shell, feature = "gpu-renderer"))]
mod gpu_present_pacing_2669_tests;
#[cfg(all(test, software_shell, feature = "gpu-renderer"))]
mod gpu_text_aa_2286_tests;
#[cfg(test)]
mod graph_canvas_wheel_tests;
#[cfg(test)]
mod hidden_animation_frames_tests;
#[cfg(all(test, software_shell))]
mod hidden_subtree_cull_2137_tests;
#[cfg(test)]
mod hidpi_pointer_tests;
pub(crate) mod hit_testing;
#[cfg(test)]
mod html_view_clip_tests;
#[cfg(test)]
mod html_view_isolation_2357_tests;
#[cfg(test)]
mod html_view_overflow_3202_tests;
#[cfg(test)]
mod html_view_swap_2636_tests;
#[cfg(test)]
mod html_view_tests;
#[cfg(test)]
mod implicit_focus_tests;
#[cfg(test)]
mod inline_draggable_2233_tests;
#[cfg(test)]
mod inline_drop_target_2246_tests;
mod key_events;
#[cfg(all(test, feature = "windowing"))]
mod key_order_3062_tests;
mod keyboard_context_menu;
#[cfg(all(test, feature = "windowing"))]
mod keyboard_context_menu_3342_tests;
mod repeat_press;
#[cfg(all(test, feature = "windowing"))]
mod spellcheck_menu_tests;
// A window's input region (#2741): the desktop shell's alone.
#[cfg(feature = "windowing")]
pub(crate) mod input_region;
#[cfg(all(test, feature = "windowing"))]
mod input_region_tests;
// Uses `perf_expect`, which exists only with the software shell.
#[cfg(test)]
mod display_props_2207_tests;
#[cfg(all(test, software_shell))]
mod inline_hover_2648_tests;
#[cfg(all(test, software_shell))]
mod inline_ink_damage_1815_tests;
#[cfg(all(test, software_shell, feature = "windowing", target_os = "linux"))]
mod inline_menu_spacer_529_tests;
#[cfg(test)]
mod inline_tab_stops_2963_tests;
#[cfg(test)]
mod input_commit_tests;
#[cfg(all(test, software_shell))]
mod input_direction_2939_tests;
#[cfg(all(test, software_shell))]
mod input_horizontal_scroll_1721_tests;
#[cfg(test)]
mod input_ime_tests;
#[cfg(all(test, feature = "clipboard"))]
mod input_paste_async_tests;
#[cfg(all(test, software_shell))]
mod input_value_sanitization_1554_tests;
#[cfg(test)]
mod key_event_data_tests;
#[cfg(test)]
mod key_repeat_tests;
#[cfg(test)]
mod key_up_redraw_486_tests;
mod keyboard_scroll;
#[cfg(test)]
mod label_activation_866_tests;
#[cfg(test)]
mod late_children_716_tests;
#[cfg(all(test, feature = "windowing"))]
mod late_font_2749_tests;
#[cfg(test)]
mod list_component_marker_725_tests;
#[cfg(all(test, feature = "windowing"))]
mod menu_chord_owner_tests;
#[cfg(all(test, feature = "windowing"))]
mod menu_chord_text_focus_1169_tests;
#[cfg(test)]
mod missed_release_1028_tests;
#[cfg(test)]
mod missed_release_381_tests;
#[cfg(test)]
mod modal_footer_tests;
#[cfg(test)]
mod modal_tall_content_tests;
#[cfg(test)]
mod mouse_up_button_1087_tests;
#[cfg(all(test, software_shell))]
mod named_damage_tests;
#[cfg(test)]
mod native_select_button_1111_tests;
#[cfg(test)]
mod no_write_handler_234_tests;
#[cfg(test)]
mod node_ime_tests;
#[cfg(all(test, feature = "windowing"))]
mod nofocus_tests;
#[cfg(test)]
mod number_input_stepper_focus_1324_tests;
#[cfg(test)]
mod overlay_animation_audit_tests;
#[cfg(test)]
mod overlay_dismiss_tests;
#[cfg(test)]
mod overlay_focus_tests;
#[cfg(test)]
mod overlay_opacity_tests;
#[cfg(test)]
mod overlay_scroll_lock_tests;
#[cfg(test)]
mod overlay_z_index_tests;
#[cfg(test)]
mod padded_scroll_overflow_769_tests;
#[cfg(all(test, any(feature = "windowing", feature = "android")))]
mod paused_animation_frames_tests;
// Uses `perf_expect`, which exists only with the software shell.
#[cfg(all(test, software_shell))]
mod animation_clock_tests;
#[cfg(all(test, software_shell))]
mod animation_policy_tests;
#[cfg(all(test, software_shell))]
pub(crate) mod perf_expect;
#[cfg(all(test, software_shell, feature = "windowing"))]
mod perf_regression_editor_tests;
#[cfg(all(test, software_shell))]
mod perf_regression_tests;
#[cfg(all(test, software_shell))]
mod perf_regression_text_tests;
#[cfg(all(test, software_shell))]
mod perf_stats_tests;
#[cfg(test)]
mod popover_dropdown_transform_hit_test_tests;
#[cfg(test)]
mod stepper_window_2195_tests;
#[cfg(all(test, software_shell))]
mod transition_pacing_tests;
// Uses `perf_expect` (software shell) and names the pointer (desktop).
mod animation_clock;
#[cfg(all(test, feature = "components"))]
mod lazy_component_sheets_3315_tests;
#[cfg(all(test, software_shell, feature = "windowing"))]
mod rehover_2766_tests;
#[cfg(all(test, feature = "windowing"))]
mod render_surface_pacing_1768_tests;
#[cfg(all(test, software_shell))]
mod repaint_old_rect_tests;
#[cfg(test)]
mod review2_1514_tests;
#[cfg(all(test, feature = "windowing"))]
mod review_1429_pimble_tests;
#[cfg(all(test, feature = "windowing"))]
mod review_1481_probe_tests;
#[cfg(all(test, software_shell))]
mod review_1494_tests;
#[cfg(test)]
mod review_1514_tests;
#[cfg(all(test, feature = "windowing"))]
mod review_1670_tests;
#[cfg(all(test, feature = "windowing"))]
mod review_1699_app_probe_tests;
#[cfg(test)]
mod right_press_click_1093_tests;
#[cfg(test)]
mod right_press_focus_452_review_tests;
#[cfg(test)]
mod right_press_focus_452_tests;
#[cfg(test)]
mod rsx_onsubmit_1590_tests;
#[cfg(test)]
mod rtl_scroll_2546_tests;
#[cfg(all(test, feature = "windowing"))]
mod runtime_popup_822_tests;
#[cfg(all(test, software_shell))]
mod screenshot_capture_tests;
#[cfg(test)]
mod scroll_device_snap_1543_tests;
#[cfg(test)]
mod scroll_request_no_write_1145_tests;
#[cfg(test)]
mod scrollbar_corner_444_tests;
#[cfg(test)]
mod scrollbar_over_hoisted_1717_tests;
#[cfg(all(test, software_shell))]
mod scrollbar_range_damage_tests;
#[cfg(test)]
mod scrollbar_thumb_press_443_tests;
#[cfg(test)]
mod select_dismiss_press_3457_tests;
#[cfg(test)]
mod select_keyboard_434_tests;
mod select_keys;
#[cfg(test)]
mod select_popup_empty_option_1155_tests;
#[cfg(test)]
mod select_popup_width_tests;
#[cfg(test)]
mod select_value_order_757_tests;
mod select_widget;
#[cfg(all(test, software_shell))]
mod selection_highlight_damage_1106_tests;
#[cfg(test)]
mod selection_key_order_3347_tests;
#[cfg(test)]
mod shared_hit_tests;
#[cfg(test)]
mod single_line_insert_824_tests;
mod smooth_wheel;
#[cfg(all(test, feature = "windowing"))]
mod smooth_wheel_2287_tests;
#[cfg(all(feature = "gpu-renderer", software_shell))]
mod split_seen;
#[cfg(all(test, software_shell))]
mod stacking_flip_damage_1384_review_tests;
#[cfg(all(test, software_shell))]
mod stacking_flip_damage_1384_tests;
#[cfg(test)]
mod stepper_state_709_tests;
#[cfg(test)]
mod surface_key_fallthrough_tests;
#[cfg(all(test, feature = "windowing"))]
mod surface_pointer_tests;
#[cfg(test)]
mod tab_order_tests;
#[cfg(test)]
mod text_action_word_tests;
mod text_context_menu;
#[cfg(test)]
mod text_context_menu_tests;
mod text_selection;
#[cfg(test)]
mod text_selection_2256_tests;
#[cfg(test)]
mod text_selection_across_tests;
#[cfg(test)]
mod text_selection_chrome_tests;
mod text_selection_copy;
#[cfg(test)]
mod text_selection_copy_boxes_tests;
#[cfg(test)]
mod text_selection_copy_gesture_tests;
#[cfg(test)]
mod text_selection_copy_tests;
#[cfg(test)]
mod text_selection_gestures_tests;
mod text_selection_keys;
#[cfg(test)]
mod text_selection_keys_tests;
#[cfg(test)]
mod text_selection_leaf_tests;
#[cfg(test)]
mod text_selection_range_552_tests;
mod text_selection_text;
#[cfg(test)]
mod textarea_autosize_3203_tests;
#[cfg(test)]
mod textarea_home_end_tests;
#[cfg(test)]
mod textarea_line_bounds_3264_tests;
#[cfg(test)]
mod textarea_max_rows_tests;
#[cfg(test)]
mod textarea_newline_tests;
#[cfg(all(test, software_shell))]
mod textarea_scroll_827_tests;
#[cfg(test)]
mod textarea_text_child_tests;
#[cfg(test)]
mod textarea_vertical_arrow_tests;
#[cfg(all(test, feature = "theme"))]
mod theme_only_change_1144_tests;
mod title_tooltip;
#[cfg(all(test, software_shell))]
mod title_tooltip_tests;
#[cfg(test)]
mod trap_focus_tests;
#[cfg(test)]
mod ua_block_defaults_components_tests;
pub(crate) mod user_input;
#[cfg(all(test, software_shell, feature = "windowing"))]
mod viewport_frames_1387_tests;
#[cfg(all(test, software_shell, feature = "windowing"))]
mod viewport_inputs_349_more_tests;
#[cfg(all(test, software_shell, feature = "windowing"))]
mod viewport_inputs_349_tests;
#[cfg(all(test, software_shell, feature = "windowing"))]
mod viewport_ready_348_tests;
#[cfg(all(test, software_shell))]
mod visibility_hidden_overlay_paint_tests;
#[cfg(test)]
mod wheel_scroll_chaining_tests;
#[cfg(all(test, feature = "windowing"))]
mod window_surfaces_3c_tests;
#[cfg(all(test, feature = "windowing"))]
mod zero_box_overlay_1696_tests;

pub use devtools_keys::{DEVTOOLS_DEFAULT, DEVTOOLS_ENV, set_devtools_default};
#[cfg(any(feature = "windowing", feature = "embed", test))]
pub use focus::{ImeChange, ImeState};
pub use focus_modality::set_startup_focus_ring_default;
pub(crate) use hit_testing::*;
pub use smooth_wheel::set_smooth_wheel_scroll_default;
pub use text_context_menu::{
    TextContextMenuPresentation, TextEditAction, TextEditState, TextSpelling,
};
pub use title_tooltip::{TITLE_TOOLTIP_DELAY, set_title_tooltips_default};

mod construction;
mod document_lifecycle;
mod drag_state;
mod focus_requests;
mod focus_target;
mod focusability;
mod fonts_and_theme;
mod frame_damage;
#[cfg(all(feature = "gpu-renderer", software_shell))]
mod gpu_frame;
mod hit_memo;
mod input_caret_motion;
mod input_commands;
mod input_editing;
mod input_focus;
mod inspect_overlay;
mod keyboard_activation;
mod layout_pass;
mod pending_work;
mod perf_frame;
mod render_surfaces;
mod rinch_app;
mod scene_build;
mod scrollbar_drag;
mod tab_navigation;
mod text_selection_state;
mod viewports;
mod window_state;

use drag_state::DRAG_THRESHOLD;
pub(crate) use drag_state::{ActiveDrag, PendingDrag, SurfaceCapture};
#[cfg(feature = "windowing")]
pub(crate) use drag_state::{DropCaret, FileDrag};
pub(crate) use focus_target::{FocusTarget, PressFocus};
#[cfg(feature = "theme")]
pub(crate) use fonts_and_theme::ThemeKey;
#[cfg(software_shell)]
use frame_damage::FrameDamage;
pub(crate) use hit_memo::HitMemo;
pub(crate) use input_commands::word_around;
use input_focus::{selection_for_range, utf16_units_to_byte_offset};
#[cfg(all(test, software_shell))]
pub(crate) use perf_frame::RERENDER_EVENTS_QUEUED;
#[cfg(all(test, any(feature = "windowing", feature = "android")))]
pub(crate) use perf_frame::RERENDER_EVENTS_TEST_LOCK;
#[cfg(feature = "windowing")]
pub(crate) use perf_frame::count_doc_rerender;
use perf_frame::count_doc_rerenders;
pub(crate) use perf_frame::take_unattributed_perf;
pub use rinch_app::RinchApp;
#[cfg(all(feature = "gpu-renderer", software_shell))]
pub use scene_build::GpuFrame;
#[cfg(all(feature = "gpu-renderer", software_shell))]
pub(crate) use scene_build::SPLIT_TAINT_FRAMES;
#[cfg(all(feature = "gpu-renderer", software_shell))]
use scene_build::{GpuFrameKind, SPLIT_CAP_RETRY_FRAMES, SplitPaint};
pub(crate) use scrollbar_drag::{ScrollAxis, ScrollbarDrag};
pub(crate) use text_selection_state::{
    EndSide, HeldLinkClick, SelectionEnd, SelectionUnit, TextSelection,
};
#[cfg(feature = "windowing")]
pub(crate) use viewports::ViewportPaintInputs;
pub use viewports::ViewportRect;

use std::cell::RefCell;
use std::rc::Rc;

use rinch_core::dom::{
    DomContent, DomDocument, DomLayout, DomScroll, DomTree, NodeHandle, RenderScope,
    clear_render_scope, set_render_scope,
};

use rinch_core::events;
use rinch_dom::RinchDocument;
use rinch_dom::paint::painter::Painter;

use crate::font::{AppFont, FontData};

use crate::font::registry::AppFontList;
pub(crate) use crate::font::registry::PendingFont;

// Painter selection is ADDITIVE (issue #140): the software painter is compiled
// whenever a native shell can present via TinySkia (`software_shell`, emitted
// by build.rs = every desktop build, and android without android-gpu), and the
// Vello painter whenever anything drives `build_scene` (gpu/android-gpu/embed).
// Under desktop + embed BOTH are present (the winit shell uses `build_pixels`
// while embed `RinchContext`s use `build_scene`), and under desktop + gpu too:
// the winit shell picks one of the two at run time (`shell::renderer`).
#[cfg(software_shell)]
use rinch_dom::paint::skia_painter::TinySkiaPainter;
#[cfg(any(feature = "gpu-renderer", feature = "android-gpu", feature = "embed"))]
use rinch_dom::paint::vello_painter::VelloPainter;
use rinch_dom::text_query::byte_offset_from_position;
use rinch_editable::{EditCommand, EditableDocument, EditableState, Selection, StringDocument};
use rinch_platform::{
    AppAction, ImeEvent, Instant, KeyCode, KeyRepeat, Modifiers, MouseButton, PlatformEvent,
    UserEvent,
};
#[cfg(any(feature = "gpu-renderer", feature = "android-gpu", feature = "embed"))]
use vello::Scene;

#[cfg(feature = "windowing")]
#[cfg(feature = "debug")]
use {
    rinch_debug::{CommandReceiver, DebugCommandKind, DebugResult},
    serde_json::json,
};

#[cfg(all(test, any(feature = "windowing", feature = "android")))]
mod android_frame_clock_tests;
#[cfg(test)]
mod click_context_bounds_tests;
#[cfg(test)]
mod click_viewport_tests;
#[cfg(all(test, software_shell))]
mod drag_ghost_dirty_region_tests;
#[cfg(test)]
mod editor_enter_scroll_tests;
#[cfg(test)]
mod editor_page_keys_2020_tests;
#[cfg(test)]
mod editor_scroll_gate_tests;
#[cfg(test)]
mod editor_table_span_1182_tests;
#[cfg(test)]
mod editor_virtualized_caret_scroll_845_tests;
#[cfg(test)]
mod form_text_click_320_tests;
#[cfg(test)]
mod grapheme_hit_1684_tests;
#[cfg(test)]
mod hidden_box_hit_tests;
#[cfg(test)]
mod horizontal_scrollbar_tests;
#[cfg(test)]
mod input_caret_hit_tests;
#[cfg(test)]
mod layout_notification_tests;
#[cfg(test)]
mod oncontextmenu_viewport_tests;
#[cfg(test)]
mod pending_image_tests;
#[cfg(test)]
mod pointer_cancel_tests;
#[cfg(test)]
mod pointer_lock_2092_tests;
#[cfg(test)]
mod popup_backdrop_hit_tests;
#[cfg(all(test, software_shell))]
mod resize_vs_scrollbar_tests;
#[cfg(test)]
mod review_1687_tests;
#[cfg(test)]
mod scroll_into_view_event_tests;
#[cfg(test)]
mod scroll_into_view_nested_842_tests;
#[cfg(test)]
mod scroll_into_view_review_2014_tests;
#[cfg(test)]
mod scroll_into_view_tests;
#[cfg(all(test, software_shell))]
mod scrollbar_drag_pixel_tests;
#[cfg(test)]
mod scrollbar_over_draggable_tests;
#[cfg(test)]
mod scrollbar_over_editor_tests;
#[cfg(test)]
mod scrollbar_over_stacking_child_tests;
#[cfg(test)]
mod surface_bind_element_2219_tests;
#[cfg(test)]
mod tab_focus_tests;
#[cfg(test)]
mod transform_aware_walk_tests;
#[cfg(all(test, software_shell))]
mod video_inline_dirty_region_tests;
#[cfg(test)]
mod viewport_relayout_tests;
#[cfg(test)]
mod wheel_scroll_dispatch_tests;
#[cfg(test)]
mod window_facts_1770_tests;
