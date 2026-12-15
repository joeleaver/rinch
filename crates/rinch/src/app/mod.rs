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

mod focus_requests;
mod focusability;
mod frame_damage;
#[cfg(all(feature = "gpu-renderer", software_shell))]
mod gpu_frame;
mod input_caret_motion;
mod input_commands;
mod input_editing;
mod input_focus;
mod inspect_overlay;
mod keyboard_activation;
mod layout_pass;
mod pending_work;
mod perf_frame;
mod scene_build;
mod tab_navigation;

#[cfg(software_shell)]
use frame_damage::FrameDamage;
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
#[cfg(all(feature = "gpu-renderer", software_shell))]
pub use scene_build::GpuFrame;
#[cfg(all(feature = "gpu-renderer", software_shell))]
pub(crate) use scene_build::SPLIT_TAINT_FRAMES;
#[cfg(all(feature = "gpu-renderer", software_shell))]
use scene_build::{GpuFrameKind, SPLIT_CAP_RETRY_FRAMES, SplitPaint};

use std::cell::RefCell;
use std::rc::Rc;

use rinch_core::dom::{
    DomContent, DomDocument, DomLayout, DomScroll, DomTree, NodeHandle, RenderScope,
    clear_render_scope, set_render_scope,
};

/// Identifies which theme CSS a document is showing without holding the CSS:
/// the thread-global slot at a [generation](rinch_core::current_theme_css_generation),
/// or the document's own CSS at [`RinchApp::owned_theme_generation`].
#[cfg(feature = "theme")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ThemeKey {
    Global(u64),
    Owned(u64),
}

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

/// Viewport rectangle as (x, y, width, height) in logical pixels.
pub type ViewportRect = (f32, f32, f32, f32);

#[cfg(feature = "windowing")]
#[cfg(feature = "debug")]
use {
    rinch_debug::{CommandReceiver, DebugCommandKind, DebugResult},
    serde_json::json,
};

/// Which `data-viewport` nodes the last paint was handed a frame for, and
/// which of them it let punch a hole (issue #349); and which
/// `data-render-surface` ids it was handed a frame for (#1387).
///
/// These are inputs to paint that no DOM write carries: a surface that
/// unregisters, or delivers its first frame, changes what its node draws
/// while the node itself is untouched. So the shell hands every paint's sets
/// to [`RinchApp::install_viewport_frames`] /
/// [`RinchApp::install_viewport_holes`] /
/// [`RinchApp::note_render_surface_ids`], which compare them with these and
/// mark the nodes that differ paint-dirty.
#[cfg(feature = "windowing")]
#[derive(Default)]
pub(crate) struct ViewportPaintInputs {
    /// Names with a frame painted inline (software only; the GPU compositor
    /// draws its layers outside the scene), each with the surface whose frame
    /// it was (`ViewportFrames::sources`; `None` for a frame handed over with
    /// no source). The id is part of the input (#1388): with two surfaces
    /// registered under one name, the one on screen can go and leave the
    /// other's frame in the name's slot, a change no name set shows. The id,
    /// not the pixel buffer: a second owner of the buffer's `Arc` would make
    /// `SurfaceWriter::submit_frame` allocate a new one every frame.
    frames: std::collections::HashMap<String, Option<usize>>,
    /// The `RenderSurface` ids with a frame painted inline (#1387).
    surfaces: std::collections::HashSet<usize>,
    /// `rinch_dom::paint::set_active_viewports`' argument: the names that
    /// punch, or `None` for "every viewport punches" — which is also what a
    /// paint nobody installed anything for uses, hence the default.
    holes: Option<std::collections::HashSet<String>>,
}

// ── Drag-and-drop state ──────────────────────────────────────────────────────

/// A render surface holding a pointer's press — see
/// [`RinchApp::surface_captures`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SurfaceCapture {
    /// The pointer (`SurfacePointer::id`).
    pub pointer: u64,
    /// The pointer as its press reported it (device kind, primary), for the
    /// `PointerCancel` that ends a capture without a release.
    pub device: crate::render_surface::SurfacePointer,
    /// The button whose press armed it: only that button's release ends it
    /// (#1087 — a release of another button while it is held is a chord).
    pub button: MouseButton,
    /// The surface's id.
    pub surface: usize,
    /// The surface's DOM node, for local coordinates.
    pub node: u64,
}

/// Pending drag: mousedown happened on a draggable element but the movement
/// threshold has not yet been crossed.
pub(crate) struct PendingDrag {
    /// The DOM node with `draggable="true"`.
    pub node_id: u64,
    /// Mouse position at mousedown, in **logical** (CSS) pixels — the space
    /// every `PlatformEvent` pointer coordinate arrives in (#299).
    pub mousedown_pos: (f32, f32),
}

/// An OS file drag over the window (#1649), from its first
/// `FileHoverEnter`/`FileDragMoved` to its drop, its `FileHoverCancelled`, or
/// the first event that proves it is over without either
/// ([`RinchApp::end_file_drag`]).
#[cfg(feature = "windowing")]
pub(crate) struct FileDrag {
    /// The pointer, logical px.
    pub(crate) cursor: (f32, f32),
    /// Whether a hovered path is named like a picture
    /// ([`event_dispatch::path_looks_like_an_image`]). The bytes cannot be read
    /// until the drop.
    pub(crate) picture: bool,
    /// Whether the hovered paths have been named (a `FileHoverEnter` per
    /// path). The shell reads a drag's `text/uri-list` asynchronously
    /// (`shell::os_file_drag`, #1962), so a drag hovers path-less until it
    /// arrives, and for good when it cannot be read: such a drag is claimed
    /// on the editor's say alone, and a drop of no picture inserts nothing.
    pub(crate) paths_known: bool,
    /// Set by a pointer move heard while the drag was live: the caret is
    /// hidden and the edge-band scroll stopped, but the shown position and
    /// the `data-onfiledragenter` target are kept for the drop. On X11 the
    /// release's crossing Enter reaches the window (as a move) before the
    /// drop does ([`RinchApp::suspend_file_drag`]). A hover after it starts
    /// a new drag.
    pub(crate) suspended: bool,
    /// The drop caret shown for it, while the pointer is over an editor that
    /// would take the drop.
    pub(crate) caret: Option<DropCaret>,
}

/// Where an OS file drag over an editor would land, as its drop caret shows
/// it (#1649).
#[cfg(feature = "windowing")]
pub(crate) struct DropCaret {
    pub(crate) container: u64,
    pub(crate) handle: crate::editor::EditorHandle,
    pub(crate) pos: rinch_editor_core::Pos,
    /// The document `pos` is a position in: a drop after it changed resolves
    /// its point again.
    pub(crate) doc: rinch_editor_core::Node,
}

/// Active drag: movement threshold was crossed, snapshot captured.
pub(crate) struct ActiveDrag {
    /// The draggable source element.
    pub node_id: u64,
    /// Captured painting of the source element's subtree (at origin).
    #[cfg(any(feature = "gpu-renderer", feature = "android-gpu", feature = "embed"))]
    pub snapshot: VelloPainter,
    /// The software renderer's ghost, a pixmap of the source element's
    /// subtree: `snapshot_bounds` out to whole pixels, within a surface's
    /// width and height of the grab point. Owed, not painted, where the GPU
    /// presents the window (#3065; `drag_ghost_software`).
    #[cfg(software_shell)]
    pub(crate) snapshot_software: drag_ghost_software::SoftwareSnapshot,
    /// Where the snapshot paints, in physical pixels around its origin,
    /// measured once when the drag starts
    /// (`rinch_dom::paint::paint_subtree_bounds`): the box, and whatever its
    /// subtree draws past it. A subtree that cannot be bounded (a `fixed` or
    /// `sticky` descendant) is drawn clipped to its box through its own
    /// transform (the bounding box of the box as drawn), and this is that
    /// box (#3065).
    #[cfg(software_shell)]
    pub snapshot_bounds: peniko::kurbo::Rect,
    /// Offset within the element where the grab happened, relative to its
    /// top-left, in **logical** pixels: it is `mousedown_pos` minus the node's
    /// layout origin, and `mousedown_pos` is a logical pointer position (#299).
    /// The snapshot beside it is *not* logical — see [`Self::ghost_translate`].
    pub anchor: (f32, f32),
    /// Current cursor position, in **logical** pixels (#299).
    pub cursor: (f32, f32),
    /// Node ID of the current drop target (if hovering over one).
    pub over_target: Option<u64>,
}

#[cfg(any(
    feature = "gpu-renderer",
    feature = "android-gpu",
    feature = "embed",
    software_shell
))]
impl ActiveDrag {
    /// Where to put the ghost so the grabbed point stays under the pointer, in
    /// **device** pixels.
    ///
    /// The one place in the pointer path where the two spaces meet, and the
    /// reason it is a named function rather than two copies of an expression:
    /// `cursor` and `anchor` are both *logical* (#299), while `snapshot` was
    /// rasterised by `paint_subtree` at `scale` and is blitted into a
    /// *physical*-pixel framebuffer. Dropping the `* scale` puts the ghost at
    /// `1/scale` of the distance it should travel and `scale` times too close
    /// to the window origin — visible at 2x, invisible at 1x, and invisible to
    /// any test that recomputes the expression instead of calling this.
    pub(crate) fn ghost_translate(&self, scale: f64) -> (f64, f64) {
        (
            (self.cursor.0 - self.anchor.0) as f64 * scale,
            (self.cursor.1 - self.anchor.1) as f64 * scale,
        )
    }
}

/// Movement threshold in physical pixels before a drag activates.
const DRAG_THRESHOLD: f32 = 5.0;

// ── Read-only text selection ────────────────────────────────────────────────

/// State for read-only text selection (non-contenteditable), which may run
/// across several IFC roots (`text_selection.rs`).
pub(crate) struct TextSelection {
    /// The IFC root where the selection started (the anchor's root).
    pub(crate) ifc_node_id: u64,
    /// Selection anchor (byte offset in the anchor root's flat text, set on
    /// mousedown).
    pub(crate) anchor_offset: usize,
    /// The IFC root the focus is in (updated on mousemove).
    pub(crate) focus_node: u64,
    /// Selection focus/cursor (byte offset in the focus root's flat text).
    pub(crate) focus_offset: usize,
    /// The roots that carry a part of the highlight now, with the ranges
    /// each carries.
    pub(crate) painted: Vec<(u64, Vec<(usize, usize)>)>,
    /// The document's selectable roots, for this layout
    /// (`text_selection_text::RootsCache`).
    pub(crate) cache: Option<Box<text_selection_text::RootsCache>>,
    /// The hit-cache generation the highlight was last written at.
    pub(crate) painted_generation: u64,
    /// Where the press that started it was, and whether the pointer has moved
    /// far enough from there to drag: a double- or triple-click's word or
    /// paragraph is not collapsed by the jitter after the click.
    pub(crate) press: (f32, f32),
    pub(crate) dragged: bool,
    /// Which side of the boxes standing at its offset each end is on: an
    /// offset where an inline-block or a float stands cannot say. Set where
    /// the end is made; the anchor keeps its side when the focus moves.
    pub(crate) anchor_side: EndSide,
    pub(crate) focus_side: EndSide,
    /// The word or paragraph a double or triple click selected: a
    /// Shift+click after it extends by that unit (#2256). `None` for a
    /// selection made by a single press.
    pub(crate) unit: Option<SelectionUnit>,
    /// The window x a Shift+Up / Shift+Down aims at, kept across a run of
    /// them (`text_selection_keys`); any other change drops it.
    pub(crate) goal_x: Option<f32>,
}

/// One end of a read-only selection: a root, a byte offset in its text,
/// and the side of the boxes there it is on.
pub(crate) type SelectionEnd = (u64, usize, EndSide);

/// What a double or triple click selected ([`TextSelection::unit`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SelectionUnit {
    /// A paragraph (a triple click), else a word.
    pub(crate) paragraph: bool,
    pub(crate) start: SelectionEnd,
    pub(crate) end: SelectionEnd,
}

/// Which side of the boxes at its offset a selection end is on (review of
/// #2249, Chrome 156). The copy (`text_selection_copy`) reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct EndSide {
    /// After the in-flow atomic inlines (`inline-block`, picture, inline
    /// table) at its offset: a point past such a box hit-tests to after it.
    /// A start after them leaves them out, an end after them takes them.
    pub(crate) after_inline: bool,
    /// Whether the floats and positioned boxes at its offset are in the
    /// selection. A float is on no line, so a press or drag never takes
    /// one: Select All's ends do, and a double click's word running on
    /// into one (#2259).
    pub(crate) takes_floats: bool,
}

/// A press on a link inside selectable text, held for the release: a click
/// on a link follows it, a drag across it selects (`text_selection.rs`).
pub(crate) struct HeldLinkClick {
    pub(crate) node_id: u64,
    pub(crate) handler_id: usize,
    pub(crate) text_hit: events::TextHitInfo,
    pub(crate) at: (f32, f32),
    pub(crate) viewport: (f32, f32),
    pub(crate) link: Option<String>,
}

// ── Scrollbars ───────────────────────────────────────────────────────────────

/// Which of a scroll container's two scrollbars an interaction is about.
///
/// One enum rather than a vertical and a horizontal copy of everything: the
/// thumb arithmetic is identical once you name the axis, and a single pointer
/// can only ever be dragging one bar, which a pair of parallel `Option` fields
/// would let the type system forget (#178).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ScrollAxis {
    /// The bar down the right-hand edge, moving `scroll_offset.1`.
    Vertical,
    /// The bar along the bottom edge, moving `scroll_offset.0`.
    Horizontal,
}

impl ScrollAxis {
    /// The component of a pointer position that moves this bar's thumb.
    pub(crate) fn along(self, x: f32, y: f32) -> f32 {
        match self {
            ScrollAxis::Vertical => y,
            ScrollAxis::Horizontal => x,
        }
    }
}

/// State for an active scrollbar drag operation.
///
/// Axis-generic: `start_pos` and every distance in [`ScrollbarDrag::track`] are
/// read along [`ScrollbarDrag::axis`].
pub(crate) struct ScrollbarDrag {
    /// The node ID of the scroll container being scrolled.
    pub node_id: u64,
    /// Which bar is being dragged.
    pub axis: ScrollAxis,
    /// The pointer coordinate along `axis` where the drag started, in the
    /// container's **own** space (`hit_testing::pointer_in_node`) — the space
    /// `ScrollbarDrag::container_size` and the painted thumb live in, so a
    /// drag inside a transformed container tracks the thumb (#203). See also
    /// the coordinate-space note on [`ScrollbarHit`] for the DPI question
    /// (#299), which is unrelated and still open.
    pub start_pos: f32,
    /// The scroll offset along `axis` when the drag started.
    pub start_scroll: f64,
    /// The bar's geometry along `axis`, captured at the press — the *paint
    /// pass's* own numbers, so the thumb moves exactly as far as the pointer
    /// does (#400).
    pub track: rinch_dom::paint::scrollbar::ScrollbarTrack,
}

// ── Focus arbiter ────────────────────────────────────────────────────────────

/// What currently owns keyboard / IME input. Exactly one target is focused at a
/// time — the [`RinchApp::set_focus_target`] choke-point tears the previous one
/// down before installing the next, so focus is **mutually exclusive by
/// construction** (design A10). The runtime routes `KeyDown`/`KeyUp` (and `Ime`)
/// by matching on this single field instead of the old order-dependent
/// interceptor-then-fallback chain that caused the dual-arm routing bugs.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum FocusTarget {
    /// Nothing focused — keys fall through to the global handlers (DevTools,
    /// inspect mode, Tab navigation, read-only text-selection caret motion).
    #[default]
    None,
    /// A render surface (game viewport / custom renderer), by surface id.
    Surface(usize),
    /// An `<input>`/`<textarea>` (the rinch-editable engine), by DOM node id.
    Input(u64),
    /// A native `<select>` whose popup is open, by the select's DOM node id. The
    /// popup nodes and highlight live in [`RinchApp::open_select`] (issue #121).
    Select(u64),
    /// A rich-text editor (`rinch-editor-core`) instance, by container node id.
    #[cfg(feature = "windowing")]
    Editor(u64),
    /// A generic focusable DOM node (`tabindex >= 0`, no text engine), by DOM
    /// node id — a custom control reached via Tab or `request_focus`
    /// (issue #228). Enter/Space dispatch its click handler; it drives no IME.
    Node(u64),
}

/// What a pointer press does to the keyboard claim — the answer
/// [`RinchApp::resolve_click_focus`] gives, and the one both the mousedown
/// claim and `handle_click`'s release check act on.
///
/// Distinct from [`FocusTarget`] because "focus nothing" and "leave focus
/// alone" are different instructions, and telling them apart is the whole of
/// issue #312: without a `Preserve`, a toolbar button over an editor had no
/// way to take the click without taking the keyboard.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PressFocus {
    /// The press focuses this node.
    Node(u64),
    /// The press focuses nothing of its own, so a generic node's claim is
    /// released. (An `<input>` under the press is claimed separately, on the
    /// click path, by the text engine.)
    Release,
    /// The press declines to move focus at all (`data-nofocus`): whatever holds
    /// the keyboard keeps it — editor, input, surface or node — and the click
    /// still fires.
    Preserve,
}

/// One remembered hit-test answer: the document and the hit cache generation
/// it was computed at, the point asked about, and the answer (#908).
#[derive(Clone, Copy, Debug)]
pub(crate) struct HitMemo {
    doc_key: u64,
    generation: u64,
    x: u32,
    y: u32,
    hit: Option<u64>,
    /// Where the event's click and drag walks start there
    /// (`hit_testing::event_target_at` of `hit`, else `hit`), once something
    /// asked: `None` until then (#2648, #2647). The element the event
    /// targets (`RinchApp::shared_target`) is read from it.
    target: Option<Option<u64>>,
}

// ── RinchApp ─────────────────────────────────────────────────────────────────

/// Platform-agnostic application state.
///
/// The runtime shell creates a `RinchApp`, mounts the component, and then
/// repeatedly calls [`handle_event`](RinchApp::handle_event) for each
/// platform event. The returned [`AppAction`]s tell the shell what to do
/// (request redraw, exit, etc.).
#[allow(dead_code)] // Some fields are only used behind feature gates (debug, theme)
pub struct RinchApp {
    /// Component function to render (consumed on mount).
    #[allow(clippy::type_complexity)]
    pub(crate) component: Option<Box<dyn FnOnce(&mut RenderScope) -> NodeHandle>>,
    /// Render scope (kept alive for effects).
    /// Declared before `doc` so it drops first — Scope::dispose() runs effects
    /// that may access the document via `Weak<RefCell<DomDocument>>`, and the doc
    /// must still be alive at that point.
    pub(crate) _render_scope: Option<Rc<RefCell<RenderScope>>>,
    /// The document (shared with RenderScope).
    pub(crate) doc: Option<Rc<RefCell<RinchDocument>>>,
    /// GPU painter (reused across frames). Wraps vello::Scene.
    #[cfg(any(feature = "gpu-renderer", feature = "android-gpu", feature = "embed"))]
    pub(crate) painter: VelloPainter,
    /// Whether `painter` holds the whole document, not a partial frame's
    /// pruned encoding (#1718): `build_scene` re-encodes when it does not.
    #[cfg(any(feature = "gpu-renderer", feature = "android-gpu", feature = "embed"))]
    pub(crate) scene_is_full: bool,
    /// Whether `painter` holds a frame painted for the split compositor
    /// (the embed overlay, #1866) rather than a plain scene.
    #[cfg(any(feature = "gpu-renderer", feature = "android-gpu", feature = "embed"))]
    pub(crate) scene_sliced: bool,
    /// The split-layer path (#1865, `docs/design/split-layer-gpu-surfaces.md`):
    /// whether this window splits GPU surfaces out of the scene this frame
    /// (the runtime decides, [`Self::set_split_enabled`]); the surfaces it
    /// keeps split and their regions; the change the last painted frame made,
    /// for the renderer (`Self::take_split_change`); and how many frames
    /// splitting stays off after a slice was tainted (D5a).
    #[cfg(all(feature = "gpu-renderer", software_shell))]
    split: SplitPaint,
    /// Software painter (reused across frames). Uses tiny-skia for CPU rendering.
    #[cfg(software_shell)]
    pub(crate) skia_painter: Option<TinySkiaPainter>,
    /// Which pixels `skia_painter` holds: changed by every
    /// [`Self::build_pixels`] that changed one (#2698), so a window's
    /// surface that was given this number already shows them.
    #[cfg(software_shell)]
    pixels_generation: u64,
    /// What each recent generation of `skia_painter`'s pixels changed, so a
    /// present copies only that (#3312).
    #[cfg(software_shell)]
    pub(crate) pixels_log: pixels_log::PixelsLog,
    /// Parley layout context for paint-time text layout (debug screenshots).
    #[cfg(feature = "debug")]
    pub(crate) paint_layout_cx: parley::LayoutContext<peniko::Brush>,
    /// Current cursor position.
    pub(crate) cursor_pos: Option<(f32, f32)>,
    /// Active scrollbar drag state.
    pub(crate) scrollbar_drag: Option<ScrollbarDrag>,
    /// Pending drag-and-drop: mousedown on draggable, awaiting threshold.
    pub(crate) pending_drag: Option<PendingDrag>,
    /// Active drag-and-drop: threshold crossed, snapshot captured.
    pub(crate) active_dnd: Option<ActiveDrag>,
    /// Surface currently being dragged over (for DragEnter/DragLeave dispatch).
    /// Stores (surface_id, dom_node_id).
    pub(crate) drag_over_surface: Option<(usize, u64)>,
    /// When the last drag auto-scroll tick scrolled
    /// ([`Self::tick_drag_auto_scroll`]); `None` while the pointer of the drag
    /// in flight is in no band, and with no drag.
    pub(crate) drag_auto_scroll_at: Option<Instant>,
    /// The hit test the element drag in flight last resolved its target with
    /// ([`Self::track_drag_pointer`]), for the auto-scroll tick to reuse.
    pub(crate) drag_hit_memo: Option<HitMemo>,
    /// The element under the pointer and its ancestors, innermost first, as
    /// `onmouseenter`/`onmouseleave` last saw them
    /// (`dispatch_enter_leave`, #2648).
    pub(crate) hover_chain: Vec<u64>,
    /// The mouse left the window while a press held the pointer (a `Drag`,
    /// an element or scrollbar drag, a text selection, a surface's press):
    /// the leave is owed, and applied once nothing holds the pointer, unless
    /// a move inside the window came first (#2672 review; Chrome fires no
    /// `mouseleave` while the pointer is captured).
    pub(crate) left_while_captured: bool,
    /// The mouse is in the window, as its last move said: set by a mouse
    /// move inside the viewport, cleared by one outside it, by a move from
    /// a finger or a pen (no hover from touch, and a pen that leaves its
    /// range says nothing), and by the mouse leaving the window. Only then
    /// is hover hit-tested again under a still pointer (#2766).
    pub(crate) mouse_in_window: bool,
    /// `NodeTree::geometry_epoch` when hover last hit-tested
    /// (`RinchApp::hover_at`). A frame that moved it may have moved what is
    /// under a still pointer (`RinchApp::rehover_still_pointer`, #2766).
    pub(crate) hover_epoch: u64,
    /// The cursor shape hover last asked for, so hit-testing again under a
    /// still pointer asks for one only when it changes.
    pub(crate) hover_cursor: Option<rinch_platform::CursorStyle>,
    /// The [`ThemeKey`] of the theme CSS last loaded into the document (for
    /// change detection).
    #[cfg(feature = "theme")]
    pub(crate) last_theme_key: Option<ThemeKey>,
    /// Per-document theme owned by this app (issue #138). `None` = follow
    /// the thread-global theme slot (the single-root shell/web/android paths).
    /// Embed contexts set this so creating another context on the same thread
    /// never restyles this one. Written through [`Self::set_owned_theme`],
    /// which keeps `owned_theme_generation` in step.
    pub(crate) owned_theme_css: Option<rinch_core::ThemeCss>,
    /// Bumped whenever `owned_theme_css` changes; the owned half of [`ThemeKey`].
    #[cfg(feature = "theme")]
    pub(crate) owned_theme_generation: u64,
    /// The props of the owned theme while it follows the colour scheme
    /// (#3277), to generate it again when the scheme changes
    /// (`Self::adopt_color_scheme`). Written by `Self::set_owned_theme_props`.
    #[cfg(feature = "theme")]
    pub(crate) owned_theme_following: Option<rinch_core::element::ThemeProviderProps>,
    /// Timestamp of last mouse click (for multi-click detection).
    pub(crate) last_click_time: Instant,
    /// Position of last mouse click.
    pub(crate) last_click_pos: (f32, f32),
    /// The node the last press landed on: where a keyboard scroll starts
    /// when nothing has focus (#2977), as Chrome's does.
    pub(crate) keyboard_scroll_anchor: Option<u64>,
    /// Current click count (1 = single, 2 = double, 3 = triple).
    pub(crate) click_count: u8,
    /// Font context for hit testing (reused across frames).
    pub(crate) hit_test_font_cx: parley::FontContext,
    /// Parley layout context for hit testing, paired with `hit_test_font_cx`
    /// and reused across clicks. Caret placement rebuilds a field's text layout
    /// to ask which character a click landed on; a `LayoutContext::new()` per
    /// click would throw away the shaping caches every time. Not the document's
    /// own `layout_cx` — reaching that would mean holding the document's
    /// `RefCell` mutably right in the middle of click dispatch.
    pub(crate) hit_test_layout_cx: parley::LayoutContext<peniko::Brush>,
    /// Window properties for configuring borderless, transparent, etc.
    pub(crate) window_props: Option<rinch_core::element::WindowProps>,
    /// Current keyboard modifier state.
    pub(crate) modifiers: Modifiers,
    /// Whether the Vello scene needs to be rebuilt.
    pub(crate) scene_dirty: bool,
    /// A component drag's `on_move` changed the document and the layout that
    /// shows it has not run: the drag arm of `MouseMove` defers it to the
    /// frame. Any event other than a move settles it first (`handle_event`),
    /// so a release, press or wheel in the same batch is judged against the
    /// box where the last move put it. Cleared by `resolve_and_repaint`.
    pub(crate) drag_layout_owed: bool,
    /// The last hit test the shell ran for the event being handled, and what
    /// it was asked: see [`Self::shared_hit`]. Cleared at the top of every
    /// `handle_event` (#908).
    pub(crate) hit_memo: std::cell::Cell<Option<HitMemo>>,
    /// Text rendering scale for HiDPI/mobile (applied to Parley font sizes).
    pub(crate) text_scale: f32,
    /// Display scale factor pushed into Stylo's `Device` (issue #211): drives
    /// `resolution` media queries, `image-set()` and border-width snapping.
    /// Distinct from `text_scale` (glyph rasterization) — this one changes
    /// which CSS rules match, never layout geometry.
    pub(crate) device_pixel_ratio: f64,
    /// Whether we have a previous frame's pixels for dirty region caching.
    #[cfg(software_shell)]
    pub(crate) has_previous_frame: bool,
    /// Whether the last frame was built for the GPU (`build_gpu_frame`, or
    /// `build_scene` for an embedded context; `note_gpu_frame`)
    /// rather than the software renderer (`build_pixels`): which one presents
    /// the window, so a drag paints the software ghost only for the second.
    #[cfg(software_shell)]
    pub(crate) presents_gpu_frames: bool,
    /// Why `has_previous_frame` was last cleared, for the next frame's
    /// `repaint_full_*` counter (see [`Self::invalidate_previous_frame`]).
    #[cfg(software_shell)]
    pub(crate) full_repaint_reason: Option<rinch_dom::perf::FullRepaintReason>,
    /// The document's own reactive counters
    /// ([`rinch_core::reactive::doc_reactive_counters`]) as of the last
    /// [`Self::end_perf_frame`], so the next one folds in only the delta.
    pub(crate) perf_reactive_seen: rinch_core::reactive::ReactiveCounters,
    /// The document's own `ReRender`s as of the last [`Self::end_perf_frame`].
    pub(crate) perf_rerender_seen: u64,
    /// Whether the document's reactive work is counted on its own (#2798):
    /// `false` for a document whose frames nobody ends (DevTools, a
    /// windowless app's root), whose work is then nobody's, on the frames of
    /// a thread's only window or on the pass line, rather than on no line.
    pub(crate) counts_own_perf: bool,
    /// The framebuffer rect the drag ghost occupied in the frame currently on
    /// screen, in device pixels — `None` when the last frame drew no ghost.
    ///
    /// The ghost is blitted straight into the framebuffer after the document
    /// paint, so no DOM node owns those pixels and `compute_dirty_region` is
    /// blind to them. Without carrying the rect forward, the frame that stops
    /// drawing the ghost never clears where it used to be and it stays on
    /// screen until something else happens to dirty that area (#173).
    #[cfg(software_shell)]
    pub(crate) last_ghost_rect: Option<peniko::kurbo::Rect>,
    /// The framebuffer rect the inspect highlight covered in the frame on
    /// screen, in device pixels — the ghost's twin, for the same reason: no
    /// DOM node owns those pixels, so the frame that moves or drops the
    /// highlight is told where it was.
    #[cfg(software_shell)]
    pub(crate) last_inspect_rect: Option<peniko::kurbo::Rect>,
    /// Set by [`Self::mark_scene_dirty`]: something asked for a repaint
    /// without naming what it changed. A frame whose damage is otherwise empty
    /// then repaints in full (`repaint_full_unattributed`). Every framework
    /// site names its damage (a paint-dirty node, or an overlay rect) and
    /// goes through [`Self::request_repaint`] instead.
    pub(crate) repaint_unattributed: bool,
    /// The viewport inputs the last paint was handed — see
    /// [`ViewportPaintInputs`] (issue #349).
    #[cfg(feature = "windowing")]
    pub(crate) viewport_inputs: ViewportPaintInputs,
    /// The data-oninput handler ID for the currently focused text input.
    pub(crate) focused_input_handler_id: Option<usize>,
    /// Current accumulated text value for the focused text input.
    pub(crate) focused_input_value: String,
    /// The focused input's value at the last commit point — focus-take, or an
    /// Enter commit — for the `data-onchange` commit boundary (issue #226).
    /// `focused_input_value` is the live per-keystroke buffer, so "did the
    /// gesture change anything" needs this separate snapshot: re-reading the
    /// `value` attribute at teardown would be circular for controlled inputs
    /// (the attribute tracks the live buffer). Seeded only when
    /// [`Self::set_focus_target`] reports an actual focus change — a re-click
    /// inside the already-focused input moves the caret, not the baseline.
    pub(crate) focused_input_baseline: String,
    /// Editable state for the focused text input (cursor, selection, undo).
    pub(crate) focused_input_state: Option<EditableState<StringDocument>>,
    /// DOM node ID of the currently focused text input.
    pub(crate) focused_input_node_id: Option<u64>,
    /// A `NodeHandle::set_selection_range`/`select()` request (issue #552)
    /// for a node that was **not** the focused input when it arrived,
    /// keyed by node id: UTF-16 `(start, end, direction)`. Consulted by
    /// `try_focus_input` when that node next gains the keyboard, the same
    /// "set now, honoured at the next focus" rule a browser's own
    /// `setSelectionRange()` follows on an unfocused control. A request for
    /// the input that is *already* focused never lands here — it is applied
    /// straight to `focused_input_state` by
    /// `apply_or_stash_text_selection` and this map is left alone.
    pub(crate) pending_text_selection:
        std::collections::HashMap<u64, (usize, usize, rinch_core::dom::SelectionDirection)>,
    /// In-progress IME composition (preedit) for the focused `<input>`: the
    /// composing string and an optional `(begin, end)` byte cursor within it.
    /// Rendered inline at the input caret as an underlined overlay (via the
    /// `data-preedit` attribute) and never part of the input's committed value.
    pub(crate) focused_input_preedit: Option<(String, Option<(usize, usize)>)>,
    /// The horizontal goal of the last ArrowUp/ArrowDown in a `<textarea>`
    /// (issue #307): `(node, caret generation after the move, x)`. A run of
    /// vertical moves keeps aiming at the column it started from, as a
    /// browser does, so a short line in between does not pull the caret left
    /// for good. Blink's rule: the goal holds only while the last change to
    /// the field's caret or text was a vertical move. That is decided by
    /// [`Self::input_caret_generation`], not by comparing the selection: a
    /// Left then Right, or a typed character then Backspace, puts the field
    /// back exactly as the vertical move left it and must still drop the goal.
    pub(crate) input_vertical_goal: Option<(u64, u64, f32)>,
    /// Which platform's caret keys text fields and the rich editor follow
    /// (issue #951): [`TextKeymap::host`], set otherwise only by tests, which
    /// drive the macOS keymap on any host.
    pub(crate) text_keymap: TextKeymap,
    /// Bumped by every [`Self::sync_input_cursor_to_dom`] — the one place a
    /// focused field's caret, selection or text reaches the DOM from an edit
    /// command, a click, a focus change, an IME commit or an adopted
    /// programmatic `value` write. A vertical move records the generation its
    /// own sync produced; any later sync invalidates its goal.
    pub(crate) input_caret_generation: std::cell::Cell<u64>,
    /// The affinity the next [`Self::sync_input_cursor_to_dom`] writes for
    /// the focused field's caret (#941), taken (and reset to downstream) by
    /// that sync. A vertical move or End that lands on a soft-wrap point sets
    /// it to upstream just before its sync; every other caret change syncs
    /// downstream, so the affinity never outlives the move that set it.
    pub(crate) pending_input_caret_affinity: std::cell::Cell<rinch_core::dom::CaretAffinity>,
    /// A programmatic `value` write to the focused `<input>` that arrived while
    /// an IME composition was in flight (issue #238). Adopting it then would
    /// move the caret under the composition, so it is held here and applied
    /// when the composition commits or is cancelled; a later write replaces it.
    pub(crate) focused_input_deferred_value: Option<String>,
    /// The single authority for which widget owns keyboard/IME input (design
    /// A10). Kept in lockstep with the per-engine focus state below
    /// (`focused_input_*`, the surface/editor registries) via
    /// [`Self::set_focus_target`].
    pub(crate) focus_target: FocusTarget,
    /// Bumped by every [`Self::set_focus_target`] transition (the two
    /// unmounted-editor self-heals that write `FocusTarget::None` directly
    /// leave it alone; they clear only an `Editor` target, and a paste
    /// completion also requires `Input`). A result that
    /// arrives on a later turn (a plain-control paste, issue #328) records it
    /// at the gesture and is dropped if it moved: a node id alone cannot tell
    /// "still focused" from "focused away and back", nor a recycled id.
    pub(crate) focus_epoch: u64,
    /// Work other threads have sent this app, run by
    /// [`Self::run_deferred_work`] (issue #328).
    pub(crate) deferred_work: std::sync::Arc<deferred_work::DeferredWork>,
    /// The text fields the user interacted with and their spelling marks
    /// (#2862). Empty in an app that never checked one.
    pub(crate) spelling: spellcheck::FieldSpelling,
    /// Whether the window currently has **OS** focus (issue #147).
    ///
    /// Separate from [`Self::focus_target`], which is *kept* across a window
    /// blur: the focused widget is notified and re-notified, not released
    /// (releasing would fire `data-onchange` on every alt-tab — a #226
    /// regression). This flag is what makes the difference observable — while
    /// it is `false` the runtime reports IME disabled, so the OS candidate
    /// window follows the window that actually has the keyboard.
    ///
    /// Starts `true`: a shell that never sends
    /// [`PlatformEvent::WindowFocus`] behaves exactly as it did before. The
    /// desktop shell starts its windows `false` (#2731): a window is not
    /// focused until the system says so, which `window_focused()` already
    /// answered.
    pub(crate) window_focused: bool,
    /// The element the last `focus` event was fired on, and no `blur` since
    /// (issue #2731): the active element while the window has the keyboard,
    /// `None` while it does not. [`Self::fire_focus_events`] fires the events
    /// that bring it up to date.
    pub(crate) announced_focus: Option<u64>,
    /// `autofocus` is still to be applied to the mounted document (#2731):
    /// set at mount, taken by the first focus drain that has a fresh layout.
    pub(crate) autofocus_pending: bool,
    /// The Enter/Space key currently latched by a `FocusTarget::Node`
    /// activation (issue #228) — the **fallback** discriminator for
    /// once-per-physical-press, used only where the backend answers
    /// [`KeyRepeat::Unknown`].
    ///
    /// A backend that reports auto-repeat (desktop, Android) is believed
    /// instead, and that is issue #463: a latch is armed by one event and
    /// cleared only by a second, so a `KeyUp` that never reaches us stranded
    /// it for the rest of the session and silently killed that key on that
    /// node. Two things clear it — the matching `KeyUp`, and a
    /// [`PlatformEvent::WindowFocus`]`(false)`, since a window that lost the
    /// keyboard holds no key down — but neither is guaranteed to arrive, which
    /// is why [`RinchApp::press_is_fresh`] prefers the flag on the press
    /// itself.
    pub(crate) node_activation_held: Option<KeyCode>,
    /// The open native-`<select>` popup, if any. Present exactly when
    /// `focus_target == FocusTarget::Select(_)`. Holds the app-created popup DOM
    /// node ids and the keyboard highlight state (issue #121).
    pub(crate) open_select: Option<select_widget::OpenSelect>,
    /// The `<select>` whose open popup the current press closed (#3457).
    ///
    /// Chrome closes the popup and then delivers the press to the page,
    /// cancelling the popup again if that press re-opened it. Here the press
    /// goes on down the ordinary path, and `handle_click`'s phase 0.5 opens
    /// nothing for this control. Set by
    /// [`RinchApp::handle_open_select_press`], cleared at every press.
    pub(crate) select_closed_by_press: Option<u64>,
    /// The flag the open `<select>` popup's dismiss handler sets, and the entry
    /// it set it from (#671).
    ///
    /// A dismiss handler is an `Fn() -> bool` and closing the popup needs
    /// `&mut RinchApp`, so the handler only *asks*: it sets the flag and
    /// consumes the key. `handle_event` drains the flag the moment
    /// `dispatch_keyboard_event` returns, which is the same deferred-work shape
    /// as `PendingFocusWork`.
    ///
    /// **On the Escape path the flag cannot be set and left undrained**: it is
    /// only ever set by a handler that also returns `true`, and
    /// `dispatch_keyboard_event` answering `true` is exactly when the drain site
    /// runs. That is the whole of it today — `dispatch_dismiss` has one
    /// production caller.
    ///
    /// It is **not** a property of the flag itself, and a second caller would
    /// not inherit it. `dispatch_dismiss` is public and invites a direct call
    /// for another dismiss gesture (Android's system Back is the example its own
    /// docs give); called that way with a `<select>` open, this flag is set with
    /// nothing to drain it, so the gesture appears to do nothing and the popup
    /// closes later at whatever keystroke next reaches the drain site. A new
    /// caller must drain the flag itself, the way the Escape path does.
    pub(crate) select_dismiss_asked: Rc<std::cell::Cell<bool>>,
    pub(crate) select_dismiss_handle: Option<rinch_core::DismissHandle>,
    /// Whether the native-select popup stylesheet has been injected (once).
    pub(crate) select_css_injected: bool,
    /// The open built-in text context menu (issue #813), if any. Its dismiss
    /// entry, flag and stylesheet follow the `<select>` popup's pattern above,
    /// drain site included.
    pub(crate) open_text_menu: Option<text_context_menu::OpenTextMenu>,
    /// The menu's nodes, built on the first open and reused (hidden) after.
    pub(crate) text_menu_panel: Option<text_context_menu::TextMenuPanel>,
    pub(crate) text_menu_dismiss_asked: Rc<std::cell::Cell<bool>>,
    pub(crate) text_menu_dismiss_handle: Option<rinch_core::DismissHandle>,
    pub(crate) text_menu_css_injected: bool,
    /// Who presents the text context menu — the runtime's DOM menu, or the
    /// shell through [`AppAction::ShowTextContextMenu`].
    pub(crate) text_menu_presentation: TextContextMenuPresentation,
    /// The misspelled word the last context gesture landed on, and its
    /// suggestions (#2862, stage 3): what the menu's spelling rows and
    /// [`TextEditState::spelling`] show while the word stays selected.
    pub(crate) text_spell: Option<text_context_menu::SpellTarget>,
    /// Counts suggestion requests, so a late answer finds its own.
    pub(crate) text_spell_requests: u64,
    /// The "goal column" (a window-space x) preserved across consecutive vertical
    /// cursor moves (Up/Down) in the focused new editor, so the caret keeps its
    /// horizontal position through short lines instead of drifting to line ends.
    /// Set on the first Up/Down, reset by any other key, click, or drag.
    #[cfg(feature = "windowing")]
    pub(crate) editor_goal_x: Option<f32>,
    /// The render surface currently under the mouse cursor (for enter/leave events).
    /// Stores (surface_id, dom_node_id) so we can compute local coords during drags.
    pub(crate) hovered_surface: Option<(usize, u64)>,
    /// The render surfaces holding a press: from a press on a surface until
    /// the release of the button that started it, that pointer's moves and
    /// releases go to that surface wherever they are. One per pointer, so two
    /// fingers can each hold one. Ended without a release by the missed-release
    /// heal and a `PointerCancel` (`release_surface_captures`), and dropped
    /// when its surface is unregistered or its node leaves the document.
    pub(crate) surface_captures: Vec<SurfaceCapture>,
    /// State for read-only text selection (non-contenteditable).
    pub(crate) text_selection: Option<TextSelection>,
    /// Whether we're currently mouse-drag selecting text (read-only, non-CE).
    pub(crate) text_selecting: bool,
    /// The focused text field's mouse selection (#3255): held while its
    /// press's button is down, kept after for a Shift+press to continue.
    pub(crate) field_select: Option<field_select::FieldSelectGesture>,
    /// A link's click waiting for the release ([`HeldLinkClick`]).
    pub(crate) held_link_click: Option<HeldLinkClick>,
    /// The element the second press of a double click pressed, whose release
    /// fires `data-ondblclick` (issue #3341, `dblclick.rs`).
    pub(crate) dblclick_press: Option<u64>,
    /// Node ID of the current file-drop hover target (for enter/leave during OS drag).
    pub(crate) file_hover_target: Option<u64>,
    /// The OS file drag over the window, with its drop caret (#1649).
    #[cfg(feature = "windowing")]
    pub(crate) file_drag: Option<FileDrag>,
    /// Inspect highlight rectangle (absolute x, y, w, h in logical pixels).
    /// Set by the runtime when inspect mode is active and a node is hovered.
    pub(crate) inspect_highlight: Option<(f32, f32, f32, f32)>,
    /// The `title` tooltip (#1646): waiting, showing, or neither.
    pub(crate) title_tooltip: title_tooltip::TitleTooltipState,
    /// Smooth wheel scrolling (#2287): whether it is on, and the scrollers
    /// gliding now.
    pub(crate) smooth_wheel: smooth_wheel::SmoothWheelState,
    /// Whether the window can be seen, and when an animation tick last drew
    /// (#3328, #3329): see `animation_clock`.
    pub(crate) animation_clock: animation_clock::AnimationClockState,
    /// Whether F12 reaches DevTools (#2689).
    pub(crate) devtools_keys: devtools_keys::DevToolsKeys,
    /// Whether rinch had no use for the last `KeyDown` (#3062): see
    /// [`RinchApp::key_down_unused`].
    pub(crate) key_down_unused: bool,
    /// Whether the user's last interaction was a key press rather than a
    /// pointer press (#2170): a script's focus move then shows `:focus-visible`,
    /// as in Chrome. See `focus_modality.rs`.
    pub(crate) keyboard_modality: bool,
    /// The keyboard focus when the pointer press or release being dispatched
    /// began, or after the last script focus inside it (#3429): a change
    /// from it is the pointer moving the focus, which ends the keyboard
    /// modality. `None` outside a press. See `focus_modality.rs`.
    pub(crate) pointer_focus_mark: Option<FocusTarget>,
    /// What gave an element the focus the last time the user moved it
    /// (#3440, Blink's `LastFocusType`): a script focus shows the ring
    /// unless it was the pointer. See `focus_modality.rs`.
    pub(crate) last_user_focus: focus_modality::LastUserFocus,
    /// Whether a script focus before the user first moves the focus shows
    /// the ring (#3440): [`RinchApp::set_startup_focus_ring`].
    pub(crate) startup_focus_ring: bool,
    /// App-bundled fonts, kept for the life of the app rather than drained.
    ///
    /// `mount_component` builds a *new* document with its own font context and
    /// registers this list onto it, so the list outlives the mount that used
    /// it.
    pub(crate) pending_fonts: AppFontList,
    /// The [`rinch_dom::fonts::system_fonts_generation`] this app's font
    /// contexts were built at, read before building them. When the shared scan
    /// is refreshed (#2486) the next frame rebuilds both contexts over the new
    /// one ([`Self::adopt_refreshed_system_fonts`]).
    pub(crate) system_fonts_generation: u64,
    /// When true, `mount_component` namespaces stores/contexts under the
    /// document's `doc_key` (set by embed `RinchContext`s, issue #136). Shell
    /// roots leave this false and keep writing to the thread-global root 0.
    pub(crate) scope_context_to_doc: bool,
    /// Debug command receiver.
    #[cfg(feature = "debug")]
    pub(crate) debug_cmd_rx: Option<CommandReceiver>,
    /// Debug server handle (kept alive).
    #[cfg(feature = "debug")]
    pub(crate) _debug_server: Option<rinch_debug::DebugServer>,
    /// The modifier state from before a debug `mouse_down` that carried
    /// `modifiers`; the next debug `mouse_up` restores it after its release.
    #[cfg(feature = "debug")]
    pub(crate) debug_modifiers_to_restore: Option<Modifiers>,
    /// Whether this app's window size, scale and focus are published to
    /// `rinch::window` (#1770): on for a shell's main window, off for the
    /// DevTools panel and an embedded context.
    pub(crate) publishes_window_state: bool,
    /// Whether the window state this app publishes is its own window's
    /// rather than the thread's (#2416): on for a desktop window other than
    /// the main one, whose document's code then reads its own facts.
    pub(crate) own_window_facts: bool,
    /// The `RenderSurface` components laid out in this app's document at its
    /// last paint: the ones a surface that left since is told from (#2416).
    pub(crate) laid_out_surfaces: Vec<usize>,
    /// The content-sized mode (#2552), for a popup's document: `None` for
    /// every ordinary window.
    pub(crate) content_sized: Option<content_size::ContentSized>,
    /// The logical size this app's window was last mounted or resized to,
    /// for [`set_publishes_window_state`](Self::set_publishes_window_state).
    pub(crate) window_logical_size: Option<(f64, f64)>,
    /// The physical size of this app's window's surface, as the shell last
    /// configured it ([`set_surface_size`](Self::set_surface_size)): what
    /// [`window_physical_size`](crate::window::window_physical_size)
    /// answers. `None` until a shell sets it.
    pub(crate) surface_size: Option<(u32, u32)>,
}

impl RinchApp {
    /// Create a new `RinchApp` from a component function.
    pub fn new(component: impl FnOnce(&mut RenderScope) -> NodeHandle + 'static) -> Self {
        // Before the contexts are built: a refresh that lands in between is
        // then adopted once more, rather than missed.
        let system_fonts_generation = rinch_dom::fonts::system_fonts_generation();
        Self {
            component: Some(Box::new(component)),
            _render_scope: None,
            doc: None,
            #[cfg(any(feature = "gpu-renderer", feature = "android-gpu", feature = "embed"))]
            painter: VelloPainter::new(),
            #[cfg(any(feature = "gpu-renderer", feature = "android-gpu", feature = "embed"))]
            scene_is_full: false,
            #[cfg(any(feature = "gpu-renderer", feature = "android-gpu", feature = "embed"))]
            scene_sliced: false,
            #[cfg(all(feature = "gpu-renderer", software_shell))]
            split: SplitPaint::default(),
            #[cfg(software_shell)]
            skia_painter: None,
            #[cfg(software_shell)]
            pixels_generation: 0,
            #[cfg(software_shell)]
            pixels_log: Default::default(),
            #[cfg(feature = "debug")]
            paint_layout_cx: parley::LayoutContext::new(),
            cursor_pos: None,
            scrollbar_drag: None,
            pending_drag: None,
            active_dnd: None,
            drag_over_surface: None,
            drag_auto_scroll_at: None,
            drag_hit_memo: None,
            hover_chain: Vec::new(),
            left_while_captured: false,
            mouse_in_window: false,
            hover_epoch: 0,
            hover_cursor: None,
            #[cfg(feature = "theme")]
            last_theme_key: None,
            owned_theme_css: None,
            #[cfg(feature = "theme")]
            owned_theme_generation: 0,
            #[cfg(feature = "theme")]
            owned_theme_following: None,
            last_click_time: rinch_core::timer::now(),
            last_click_pos: (0.0, 0.0),
            keyboard_scroll_anchor: None,
            click_count: 0,
            hit_test_font_cx: rinch_dom::fonts::new_font_context(),
            hit_test_layout_cx: parley::LayoutContext::new(),
            window_props: None,
            modifiers: Modifiers::default(),
            scene_dirty: true,
            drag_layout_owed: false,
            hit_memo: std::cell::Cell::new(None),
            text_scale: 1.0,
            device_pixel_ratio: 1.0,
            #[cfg(software_shell)]
            has_previous_frame: false,
            #[cfg(software_shell)]
            presents_gpu_frames: false,
            #[cfg(software_shell)]
            full_repaint_reason: None,
            perf_reactive_seen: {
                // An app alone on its thread starts its first frame here, as
                // it always has: the thread's work before it is nobody's.
                if rinch_core::reactive::counted_doc_count() == 0 {
                    let _ = take_unattributed_perf();
                }
                Default::default()
            },
            perf_rerender_seen: 0,
            counts_own_perf: true,
            #[cfg(software_shell)]
            last_ghost_rect: None,
            #[cfg(software_shell)]
            last_inspect_rect: None,
            repaint_unattributed: false,
            #[cfg(feature = "windowing")]
            viewport_inputs: ViewportPaintInputs::default(),
            focused_input_handler_id: None,
            focused_input_value: String::new(),
            focused_input_baseline: String::new(),
            focused_input_state: None,
            focused_input_node_id: None,
            pending_text_selection: std::collections::HashMap::new(),
            focused_input_preedit: None,
            input_vertical_goal: None,
            text_keymap: TextKeymap::host(),
            input_caret_generation: std::cell::Cell::new(0),
            pending_input_caret_affinity: std::cell::Cell::new(
                rinch_core::dom::CaretAffinity::Downstream,
            ),
            focused_input_deferred_value: None,
            focus_target: FocusTarget::None,
            focus_epoch: 0,
            deferred_work: Default::default(),
            spelling: Default::default(),
            window_focused: true,
            announced_focus: None,
            autofocus_pending: false,
            node_activation_held: None,
            open_select: None,
            select_closed_by_press: None,
            select_dismiss_asked: Rc::new(std::cell::Cell::new(false)),
            select_dismiss_handle: None,
            select_css_injected: false,
            open_text_menu: None,
            text_menu_panel: None,
            text_menu_dismiss_asked: Rc::new(std::cell::Cell::new(false)),
            text_menu_dismiss_handle: None,
            text_menu_css_injected: false,
            text_menu_presentation: TextContextMenuPresentation::default(),
            text_spell: None,
            text_spell_requests: 0,
            #[cfg(feature = "windowing")]
            editor_goal_x: None,
            hovered_surface: None,
            surface_captures: Vec::new(),
            text_selection: None,
            text_selecting: false,
            field_select: None,
            held_link_click: None,
            dblclick_press: None,
            file_hover_target: None,
            #[cfg(feature = "windowing")]
            file_drag: None,
            inspect_highlight: None,
            title_tooltip: Default::default(),
            smooth_wheel: Default::default(),
            animation_clock: Default::default(),
            devtools_keys: Default::default(),
            key_down_unused: false,
            keyboard_modality: false,
            pointer_focus_mark: None,
            last_user_focus: Default::default(),
            startup_focus_ring: focus_modality::startup_focus_ring_default(),
            pending_fonts: AppFontList::new(),
            system_fonts_generation,
            scope_context_to_doc: false,
            #[cfg(feature = "debug")]
            debug_cmd_rx: None,
            #[cfg(feature = "debug")]
            _debug_server: None,
            #[cfg(feature = "debug")]
            debug_modifiers_to_restore: None,
            publishes_window_state: false,
            own_window_facts: false,
            laid_out_surfaces: Vec::new(),
            content_sized: None,
            window_logical_size: None,
            surface_size: None,
        }
    }

    /// Whether this app's document counts its reactive work on its own, for
    /// its own frames (#2798). On by default; the shell turns it off, before
    /// the mount, for a document whose frames it never ends (DevTools, a
    /// windowless app's root), so that work stays on a line someone prints.
    #[cfg(feature = "windowing")]
    pub(crate) fn set_counts_own_perf(&mut self, counts: bool) {
        self.counts_own_perf = counts;
    }

    /// Publish this app's window to [`rinch::window`](crate::window) (issue
    /// #1770): its size at [`mount_component`](Self::mount_component), and
    /// every [`PlatformEvent::Resized`], [`PlatformEvent::ScaleFactorChanged`]
    /// and [`PlatformEvent::WindowFocus`] it handles, become what
    /// [`window_size`](crate::window::window_size),
    /// [`scale_factor`](crate::window::scale_factor) and
    /// [`window_focused`](crate::window::window_focused) answer, and the
    /// surface size the shell gave (`set_surface_size`, crate-private)
    /// goes out with the size as what
    /// [`window_physical_size`](crate::window::window_physical_size) answers.
    /// Off by default; the desktop and Android shells turn it on for their
    /// main window. The display scale is published by
    /// [`set_device_pixel_ratio`](Self::set_device_pixel_ratio) too, so a
    /// window re-created at another scale is followed.
    ///
    /// Turning it on publishes the scale at once, and the size when the app
    /// has been mounted, so it may be turned on after the mount — which is
    /// how an embed host that owns one window per thread uses it with
    /// `RinchContext`, whose constructor mounts.
    pub fn set_publishes_window_state(&mut self, publish: bool) {
        self.publishes_window_state = publish;
        self.publish_window_state(self.window_facts());
    }

    /// Everything this app knows of its window but its focus, as one
    /// publish: its scale, the logical size it is laid out at, and its
    /// surface's size. What the mount, turning publishing on and a new scale
    /// publish; each fact equal to its last wakes nothing.
    fn window_facts(&self) -> crate::window::WindowFacts {
        crate::window::WindowFacts {
            scale: Some(self.device_pixel_ratio),
            size: self.window_logical_size,
            physical_size: self.surface_size,
            focused: None,
        }
    }

    /// This app's window was resized to `width` × `height` logical pixels:
    /// the document is laid out at it, and it is published with the
    /// surface's size, in one batch. The one home of what a resize does to
    /// the window's facts: the `Resized` arm and `RinchContext::resize`.
    pub(crate) fn window_resized(&mut self, width: u32, height: u32) {
        self.resize_layout(width, height);
        self.window_logical_size = Some((f64::from(width), f64::from(height)));
        self.publish_window_state(crate::window::WindowFacts {
            size: self.window_logical_size,
            physical_size: self.surface_size,
            ..Default::default()
        });
    }

    /// The logical size this app's window is laid out at from its next
    /// layout, published with the next publish: for `RinchContext`, whose
    /// new scale changes it (its host's physical size ÷ the scale) before
    /// [`Self::set_device_pixel_ratio`] publishes the scale with it.
    #[cfg(any(feature = "gpu-renderer", feature = "embed"))]
    pub(crate) fn set_window_logical_size(&mut self, width: u32, height: u32) {
        self.window_logical_size = Some((f64::from(width), f64::from(height)));
    }

    /// The physical size of this app's window's surface: the size the shell
    /// configures its surface (and the GPU renderer its swapchain) at, from
    /// the windowing system itself, never the logical size times the scale
    /// recomputed. The shell sets it before the mount and before each
    /// [`PlatformEvent::Resized`] it sends, which publishes it with the
    /// logical size, so a reader of both runs once; `RinchContext` sets the
    /// host's size, which it is given in physical pixels. Each sets it
    /// before the scale too (DevTools included), so a new scale and its
    /// surface go out in one batch ([`Self::set_device_pixel_ratio`]).
    pub(crate) fn set_surface_size(&mut self, size: (u32, u32)) {
        self.surface_size = Some(size);
    }

    /// Publish this app's window state as its own window's (#2416): what the
    /// code of its document reads, while code outside it reads the thread's
    /// (the main window's). For a desktop window other than the main one;
    /// turns publishing on.
    #[cfg(feature = "windowing")]
    pub(crate) fn set_publishes_own_window_state(&mut self) {
        self.own_window_facts = true;
        self.set_publishes_window_state(true);
    }

    /// Publish `state` if this app publishes its window (#1770): to the
    /// thread's facts, or to its own window's. Before the mount a window of
    /// its own has no document and publishes nothing here; the mount
    /// publishes under its new document's key before the component is
    /// built ([`Self::publish_window_state_as`], #2789).
    pub(crate) fn publish_window_state(&self, state: crate::window::WindowFacts) {
        self.publish_window_state_as(self.doc_key(), state);
    }

    /// [`Self::publish_window_state`] for the document whose key is `doc`:
    /// the mount's, whose document is not `self.doc` yet.
    fn publish_window_state_as(&self, doc: u64, state: crate::window::WindowFacts) {
        if !self.publishes_window_state {
            return;
        }
        if self.own_window_facts {
            if doc != 0 {
                crate::window::publish_for_window(doc, state);
            }
        } else {
            crate::window::publish(state);
        }
    }

    /// Set window properties (must be called before `mount_component`).
    pub fn set_window_props(&mut self, props: rinch_core::element::WindowProps) {
        self.window_props = Some(props);
    }

    /// Access the document (if mounted).
    pub fn doc(&self) -> Option<&Rc<RefCell<RinchDocument>>> {
        self.doc.as_ref()
    }

    /// Register an app-bundled font, and the CSS names it answers to.
    ///
    /// Call this **before** [`mount_component`](Self::mount_component): the
    /// first layout pass measures against whatever is registered when it runs,
    /// and a face that arrives afterwards can only reflow what has already been
    /// drawn. Registering late is still honoured — it reaches the live
    /// document as well as the next mount — it is simply a frame behind.
    /// [`App::fonts`](crate::App::fonts) is the way to have no ordering to get
    /// wrong at all.
    ///
    /// See [`AppFont`] for what a face is reachable *as*: registering it is
    /// enough for `font-family: <its own name>`, and nothing else. A generic
    /// like `monospace` is a slot, not a name, and is only answered by a face
    /// that asked to fill it.
    ///
    /// The bytes may be owned ([`AppFont::from_data`]); the app keeps them for
    /// as long as it lives and drops them with it (#2101).
    pub fn register_app_font(&mut self, font: AppFont) {
        self.register_pending(PendingFont {
            font,
            fill_empty_generics: false,
        });
    }

    /// Register every face a build bundled, in order.
    ///
    /// The one statement both shells use, so "the Android path forgot to
    /// register them" cannot be a *different* shape of code from the desktop
    /// path — it is the same call or it is missing. Order matters: two faces
    /// claiming one generic resolve in registration order.
    pub fn register_app_fonts(&mut self, fonts: &[AppFont]) {
        for font in fonts {
            self.register_app_font(font.clone());
        }
    }

    /// Register font data for text rendering, wasm-style: a face that says
    /// nothing about what it is for.
    ///
    /// The face answers its own family name, joins the last-resort fallback
    /// chain for every script (what a platform with **no** system fonts needs,
    /// and why this is the shape the wasm and embed paths have always used),
    /// and fills the generic slots of its own class — `sans-serif` and
    /// `system-ui` for a sans-serif face, `serif` for a serif, `monospace` for
    /// a fixed-pitch one, none for a script or symbol face — **only where the
    /// slot is empty** ([`rinch_dom::fonts::fill_empty_generics`]). So on wasm
    /// the default theme's stack, which ends in `sans-serif`, has a face to
    /// render with, and on a desktop, where the platform fills every slot,
    /// registering data changes no generic at all (#2102). A later face never
    /// replaces an earlier one in a slot. To put a face in a slot the platform
    /// already fills, claim it: [`register_app_font`](Self::register_app_font)
    /// with [`AppFont::sans_serif`] or [`AppFont::with_generics`].
    ///
    /// On a platform that does have system fonts, prefer `register_app_font`:
    /// see [`AppFont::script_fallback`] for what claiming every script's
    /// fallback costs there.
    ///
    /// The data should be a TrueType (.ttf) or OpenType (.otf) font file:
    /// `&'static` bytes, or owned ones ([`FontData`]), which the app drops
    /// when it is dropped (#2101).
    pub fn register_font_data(&mut self, data: impl Into<FontData>) {
        self.register_pending(PendingFont::data(data));
    }

    /// Register `font` on every font context the app has, and keep it for the
    /// next mount.
    fn register_pending(&mut self, font: PendingFont) {
        // The hit-test context is a second, independent `FontContext` used to
        // re-measure text for caret placement. It has to agree with the render
        // one glyph for glyph or a tap lands on the wrong character (issue
        // #492), so every registration goes to both.
        font.register_on(&mut self.hit_test_font_cx);
        // A font registered after the mount still belongs to the document that
        // is already on screen; without this it would reach only the *next*
        // one, which for a shell app is never.
        if let Some(doc) = &self.doc {
            let mut doc = doc.borrow_mut();
            font.register_on(&mut doc.font_cx);
            // A text control is sized from its font's metrics, cached against
            // the font properties; a new face can change which face that is
            // (#1177).
            doc.note_fonts_registered();
        }
        self.pending_fonts.push(font);
    }

    /// Whether the document answers `prefers-reduced-motion` other than the
    /// process's preference says (#2209): the OS's setting or the app's
    /// override changed since it was parsed.
    pub(crate) fn reduced_motion_owed(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| {
            d.borrow().prefers_reduced_motion()
                != rinch_dom::reduced_motion::prefers_reduced_motion()
        })
    }

    /// Re-answer `prefers-reduced-motion` in the document when it is owed
    /// ([`Self::reduced_motion_owed`]): its sheets that name the feature are
    /// re-parsed and everything restyles. Returns whether it changed.
    pub(crate) fn adopt_reduced_motion(&mut self) -> bool {
        if !self.reduced_motion_owed() {
            return false;
        }
        if let Some(doc) = &self.doc {
            doc.borrow_mut()
                .set_prefers_reduced_motion(rinch_dom::reduced_motion::prefers_reduced_motion());
        }
        self.scene_dirty = true;
        #[cfg(software_shell)]
        self.invalidate_previous_frame(rinch_dom::perf::FullRepaintReason::Invalidated);
        true
    }

    /// Whether the shared system-font scan was refreshed
    /// ([`rinch_dom::fonts::refresh_system_fonts`]) since this app's font
    /// contexts were built (#2486).
    pub(crate) fn system_fonts_owed(&self) -> bool {
        self.system_fonts_generation != rinch_dom::fonts::system_fonts_generation()
    }

    /// Rebuild both font contexts over a refreshed system-font scan, register
    /// the app's fonts on them again, and invalidate everything measured or
    /// shaped against the old fonts (#2486). A no-op, one atomic load, when
    /// nothing was refreshed. Returns whether it rebuilt.
    ///
    /// The contexts are rebuilt, not patched: a fontique collection's system
    /// part cannot be replaced, and a rescan gives every system family a new
    /// id, so the generic slots (the #322 repair, the `FontDefaults`, a face's
    /// claim) are made again from the new ids, as a start-up makes them.
    pub(crate) fn adopt_refreshed_system_fonts(&mut self) -> bool {
        if !self.system_fonts_owed() {
            return false;
        }
        self.system_fonts_generation = rinch_dom::fonts::system_fonts_generation();
        rinch_dom::fonts::rebuild_font_context(&mut self.hit_test_font_cx);
        for font in &self.pending_fonts {
            font.register_on(&mut self.hit_test_font_cx);
        }
        if let Some(doc) = &self.doc {
            let mut doc = doc.borrow_mut();
            rinch_dom::fonts::rebuild_font_context(&mut doc.font_cx);
            for font in &self.pending_fonts {
                font.register_on(&mut doc.font_cx);
            }
            // The same invalidation a late registration needs: font-metric
            // units (the #2439 cache), text controls (#1177), shaped text and
            // every text measure.
            doc.note_fonts_registered();
        }
        // A face can change with no box moving; repaint everything.
        self.scene_dirty = true;
        #[cfg(software_shell)]
        self.invalidate_previous_frame(rinch_dom::perf::FullRepaintReason::Invalidated);
        true
    }

    /// Diagnostic: test font resolution by building a small Parley layout.
    /// Returns a string like "width=X, height=Y, glyphs=N" or error info.
    pub fn diagnose_fonts(&self, font_stack: &str) -> String {
        if let Some(doc) = &self.doc {
            let mut d = doc.borrow_mut();
            let mut layout_cx: parley::LayoutContext<peniko::Brush> = parley::LayoutContext::new();
            let text = "Test";
            let family = rinch_dom::fonts::parley_text_family(&mut d.font_cx, font_stack, text);
            let mut builder = layout_cx.ranged_builder(&mut d.font_cx, text, 1.0, true);
            builder.push_default(parley::style::StyleProperty::FontSize(16.0));
            family.push_to(&mut builder);
            let mut layout = builder.build(text);
            layout.break_all_lines(None);
            let mut glyph_count = 0;
            for line in layout.lines() {
                for item in line.items() {
                    if let parley::layout::PositionedLayoutItem::GlyphRun(_run) = item {
                        glyph_count += _run.glyphs().count();
                    }
                }
            }
            format!(
                "font_stack='{}' width={:.1} height={:.1} glyphs={}",
                font_stack,
                layout.width(),
                layout.height(),
                glyph_count
            )
        } else {
            "no doc mounted".to_string()
        }
    }

    /// Whether the window should have a transparent background.
    pub fn is_transparent(&self) -> bool {
        self.window_props.as_ref().is_some_and(|p| p.transparent)
    }

    // ── Component mounting ───────────────────────────────────────────────

    /// Set (or clear) this document's own theme as this CSS alone, with no
    /// component sheets: for tests.
    #[cfg(all(test, feature = "theme"))]
    pub(crate) fn set_owned_theme_css(&mut self, css: Option<String>) {
        self.set_owned_theme(css.map(rinch_core::ThemeCss::from_text));
    }

    /// Set (or clear) this document's own theme, its component sheets
    /// separate from its head (#3315). Embed contexts are the only
    /// production caller.
    #[cfg(feature = "theme")]
    #[cfg_attr(
        not(any(feature = "gpu-renderer", feature = "embed")),
        allow(dead_code)
    )]
    pub(crate) fn set_owned_theme(&mut self, theme: Option<rinch_core::ThemeCss>) {
        if self.owned_theme_css != theme {
            self.owned_theme_css = theme;
            self.owned_theme_generation = self.owned_theme_generation.wrapping_add(1);
        }
    }

    /// Which theme CSS [`Self::effective_theme`] would return, as a cheap
    /// key: it changes exactly when that CSS does. `resolve_and_repaint` asks
    /// this on every pass — every `ReRender` — and used to clone and compare
    /// the whole stylesheet string instead.
    #[cfg(feature = "theme")]
    pub(crate) fn theme_key(&self) -> ThemeKey {
        match self.owned_theme_css {
            Some(_) => ThemeKey::Owned(self.owned_theme_generation),
            None => ThemeKey::Global(rinch_core::current_theme_css_generation()),
        }
    }

    /// Whether the theme CSS moved since this document last applied it
    /// ([`Self::theme_key`] against `last_theme_key`). A theme change dirties
    /// no node, so, like a decoded image, it is folded into both "is there
    /// anything to do?" predicates: the Android loop resolves only when
    /// [`Self::has_pending_layout`] says so, and a dark-mode toggle from a
    /// menu item or a timer used to restyle nothing there (#1144).
    /// `resolve_and_repaint` applies it and records the key. Before a mount
    /// there is no document to restyle, so nothing is owed.
    pub(crate) fn theme_change_owed(&self) -> bool {
        #[cfg(feature = "theme")]
        {
            self.doc.is_some() && self.last_theme_key != Some(self.theme_key())
        }
        #[cfg(not(feature = "theme"))]
        {
            false
        }
    }

    /// The theme this document should be using: the per-document owned theme
    /// when set (embed contexts, issue #138), otherwise the thread-global slot
    /// (the single-root shell/web/android default).
    #[cfg(feature = "theme")]
    pub(crate) fn effective_theme(&self) -> Option<rinch_core::ThemeCss> {
        match &self.owned_theme_css {
            Some(theme) => Some(theme.clone()),
            None => rinch_core::get_current_theme(),
        }
    }

    /// Mount the component, building the initial DOM.
    ///
    /// Called once after the window and renderer are ready.
    pub fn mount_component(&mut self, viewport_width: f32, viewport_height: f32) {
        let doc = Rc::new(RefCell::new(RinchDocument::new()));
        // Its reactive work is counted on its own from here, before any of
        // its code runs, so its frames carry its work and not the thread's
        // (#2798).
        if self.counts_own_perf {
            let key = doc.borrow().doc_key();
            rinch_core::reactive::count_doc_reactive_work(key);
            count_doc_rerenders(key);
        }
        self.perf_reactive_seen = Default::default();
        self.perf_rerender_seen = 0;
        doc.borrow_mut().tree.text_scale = self.text_scale;
        // Push the display scale into Stylo before any style resolution, so a
        // document mounted on a HiDPI display resolves `resolution` media
        // queries correctly from the first paint — not after the first resize
        // (issue #211). No-op at the 1.0 default.
        doc.borrow_mut()
            .set_device_pixel_ratio(self.device_pixel_ratio as f32);
        doc.borrow_mut().tree.device_scale = self.device_pixel_ratio;
        // The window `rinch::window` describes (#1770); the shell's main
        // window is not focused until the system says so. A window with facts
        // of its own publishes them under this new document's key, before
        // its component is built (#2789): its signals then exist before any
        // code of the document reads them, so no reader in it ever falls back
        // to the thread's (the main window's) and stays subscribed to those.
        // `self.doc` is assigned only after the build, so `doc_key()` would
        // still be 0 here.
        self.window_logical_size = Some((viewport_width as f64, viewport_height as f64));
        self.publish_window_state_as(doc.borrow().doc_key(), self.window_facts());

        // Set up network image loader if feature enabled (replaces default FileImageLoader)
        #[cfg(all(
            feature = "image-network",
            not(all(target_arch = "wasm32", target_os = "unknown"))
        ))]
        {
            // One instance for the process: documents share a decode only
            // through the same loader (#2757).
            static NETWORK_LOADER: std::sync::LazyLock<
                std::sync::Arc<dyn rinch_core::image::ImageLoader>,
            > = std::sync::LazyLock::new(|| {
                std::sync::Arc::new(crate::image_loader::NetworkImageLoader)
            });
            doc.borrow_mut().tree.image_loader = Some(NETWORK_LOADER.clone());
        }

        // App-bundled fonts go on before anything is measured: this runs ahead
        // of the component, so the very first layout pass already has them.
        if !self.pending_fonts.is_empty() {
            let mut d = doc.borrow_mut();
            for font in &self.pending_fonts {
                font.register_on(&mut d.font_cx);
            }
        }

        // Load theme + component CSS into the document's stylesheet
        {
            let mut d = doc.borrow_mut();
            #[cfg(feature = "theme")]
            {
                if let Some(theme) = self.effective_theme().filter(|t| !t.is_empty()) {
                    // Must go through the theme slot (not load_css) so a later
                    // theme regeneration replaces this sheet instead of stacking
                    // a second one after the app's CSS. The component sheets
                    // are installed as elements come to use them (#3315).
                    d.set_theme_css(&theme.head);
                    d.set_component_sheets(theme.components);
                }
            }
            // Set viewport size so vh/vw units resolve correctly during DOM construction
            d.set_viewport(viewport_width, viewport_height);
        }

        // Remember the initial theme CSS so we can detect changes later
        #[cfg(feature = "theme")]
        {
            self.last_theme_key = Some(self.theme_key());
        }

        // An embed context namespaces its stores/contexts under the document's
        // doc_key for the whole mount — the component run plus every effect it
        // creates captures this root (issue #136). Shell roots don't push a
        // root and keep writing to the thread-global root 0.
        let _root_guard = self
            .scope_context_to_doc
            .then(|| rinch_core::push_context_root(doc.borrow().doc_key()));

        // The mount is this document's code running, exactly as a dispatch is:
        // mark it (issue #295). Every effect and memo the component tree
        // creates records the marker it was created under and re-enters it on
        // every later run, so this is what makes an effect built here keep
        // answering *this* document when the thread-global queue flushes it
        // inside another document's `handle_event`. It also keys what the
        // component body registers directly — an interceptor slot, a drag —
        // to this document instead of the ownerless entry.
        let _dispatching = rinch_core::push_dispatching_doc(doc.borrow().doc_key());

        // Create RenderScope
        let doc_as_dom: Rc<RefCell<dyn DomDocument>> = doc.clone();
        let body_id = doc.borrow().body();
        // A content-sized document's content goes in the box rinch makes for
        // it (#2552), under `<body>`; every other document's in `<body>`.
        let parent_id = self.content_box_parent(&doc, body_id);
        let scope = Rc::new(RefCell::new(RenderScope::new(doc_as_dom, parent_id)));

        // Set thread-local context
        set_render_scope(scope.clone());

        // Run the component
        let component = self.component.take().expect("component already consumed");
        // The root scope owns everything the component tree builds (issue
        // #141). Deliberately narrower than `_root_guard` above, which spans the
        // whole function: the owner must not cover initial layout, caret
        // updates or scroll-clamp dispatch, none of which belong to the tree.
        let root = {
            let _owner = scope.borrow().push_owner();
            let mut scope_ref = scope.borrow_mut();
            component(&mut scope_ref)
        };

        // Append root to body
        doc.borrow_mut().append_child(parent_id, root.node_id());

        clear_render_scope();

        // Initial layout
        {
            #[cfg(feature = "windowing")]
            let focused = self.focused_editor_id();
            let mut d = doc.borrow_mut();
            // New-editor: virtualize each large scroll editor BEFORE the first
            // layout so its off-screen blocks are never Parley-measured at mount.
            // The scroll-container gate reads computed `overflow-y`, so resolve
            // styles first (the `resolve_layout` below re-resolves them); the
            // post-layout pass then settles the off-screen height estimates so they
            // don't jump on the first interaction.
            #[cfg(feature = "windowing")]
            {
                d.resolve_styles();
                crate::editor::virtualization_pre_layout(&mut d, focused);
            }
            d.resolve_layout(viewport_width, viewport_height);
            #[cfg(feature = "windowing")]
            crate::editor::virtualization_post_layout(
                &mut d,
                focused,
                viewport_width,
                viewport_height,
            );
            let _ = d.take_dirty_nodes();
        }

        // New-editor phase 2 (design A3): render mounted editors' carets against
        // the fresh initial layout (the steady-state pass in resolve_and_repaint
        // short-circuits when nothing is dirty, so the first caret renders here).
        // Key off the local `doc` — `self.doc` is only assigned below, so
        // `self.doc_key()` would still be 0 here and filter every editor out.
        #[cfg(feature = "windowing")]
        crate::editor::update_all_carets(Some(doc.borrow().doc_key()), self.focused_editor_id());

        self.scene_dirty = true;
        self.doc = Some(doc.clone());
        self._render_scope = Some(scope);

        // A `focus()` the component made while it was built is applied now,
        // before the first frame (#2731): a window made shown at start could
        // otherwise be given the keyboard a turn before its field. A request
        // that needs a layout (an overlay open at mount) keeps waiting for the
        // loop's first turn, which lays out with the app's whole stylesheet.
        self.drain_focus_requests(false);
        // `autofocus` (#2731), applied by the first drain with a fresh layout
        // when nothing has the focus by then. Only a document that has one
        // owes it, so every other mount does no more work than before.
        self.autofocus_pending = doc
            .borrow()
            .tree
            .nodes
            .iter()
            .any(|(_, n)| n.attributes().contains_key("autofocus"));

        // The initial layout can clamp a scroll offset a component set during
        // construction (via set_scroll_top) — drain + notify (#144).
        self.dispatch_scroll_clamp_events();
    }

    /// This app's document identity (see `DomTree::doc_key`), or 0 before
    /// mount. Used to scope thread-local registries (bounds signals, pending
    /// focus requests) to this document (issue #134).
    pub(crate) fn doc_key(&self) -> u64 {
        self.doc.as_ref().map(|d| d.borrow().doc_key()).unwrap_or(0)
    }

    /// Dispose this app's document: the component, its scopes (their
    /// effects, handlers, stores and owned windows), then the document. The
    /// disposal runs as the document's code (#2789): an `on_cleanup` that
    /// reads a window fact reads this window's, as an effect's run does, and
    /// a request it sends is this window's, not whichever window happened to
    /// be dispatching. What it makes records no document, the document going
    /// (`push_disposing_doc`, whose documentation says what that means for an
    /// effect, a timer and a registration made there).
    ///
    /// Then the document is forgotten in every registry keyed by document
    /// ([`rinch_core::forget_doc`], #2797), what its disposal registered
    /// included. The key is read before the document is taken, while it still
    /// answers.
    ///
    /// The one teardown of a document. Where a document dies, by target:
    /// - desktop: every window's close (`ShellWindow::close` for a second
    ///   window and DevTools, the main window closed while the app runs on),
    ///   and `rinch::testing`'s `TestApp` for its main document;
    /// - a `RinchApp` dropped undisposed (an embed `RinchContext`, Android's
    ///   app, the desktop main window at the end of the event loop): `Drop for
    ///   RinchApp` calls this, so the drop is that document's teardown;
    /// - the web has no `RinchApp`: `rinch_web::RootHandle::unmount` forgets
    ///   its document.
    ///
    /// Idempotent: a second call finds no document and forgets nothing.
    pub(crate) fn dispose_document(&mut self) {
        let doc_key = self.doc_key();
        {
            let _disposing = rinch_core::push_disposing_doc(doc_key);
            drop(self.component.take());
            drop(self._render_scope.take());
            drop(self.doc.take());
        }
        rinch_core::forget_doc(doc_key);
    }

    /// Whether a background image decode is waiting to be taken into this
    /// document's cache.
    ///
    /// A shell whose frame loop only resolves when something is dirty has to
    /// ask this: a finished decode dirties no node — see
    /// `rinch_dom::image_cache::has_pending` — so an `<img>` on an otherwise
    /// idle screen is never given its pixels, and paints as nothing.
    ///
    /// Shells do not call this directly; [`Self::has_dirty_nodes`] and
    /// [`Self::has_pending_layout`] fold it in, so every existing "is there
    /// anything to do?" gate already covers it. It stays public because a shell
    /// that wants the reason on its own can ask.
    pub fn has_pending_images(&self) -> bool {
        self.doc
            .as_ref()
            .is_some_and(|d| rinch_dom::image_cache::has_pending(d.borrow().doc_key()))
    }

    /// Set the text rendering scale factor (for HiDPI / mobile).
    /// Parley will rasterize glyphs at this scale so they're crisp at physical resolution.
    /// Call before `mount_component` so initial layout uses the correct scale.
    pub fn set_text_scale(&mut self, scale: f32) {
        self.text_scale = scale;
        if let Some(doc) = &self.doc {
            doc.borrow_mut().tree.text_scale = scale;
        }
    }

    /// Set the display scale factor Stylo sees as `device_pixel_ratio`
    /// (issue #211): `resolution` media queries, `image-set()` candidate
    /// selection and border-width device-pixel snapping. It does not change
    /// layout geometry — 1 CSS px stays 1 layout unit.
    ///
    /// Call before [`mount_component`](Self::mount_component) so the initial
    /// style resolution sees the right value; calling it on a mounted app (a
    /// window dragged to a display with a different scale) marks the document
    /// style- and layout-dirty, and the next resolve restyles it. No-op when
    /// the value is unchanged.
    pub fn set_device_pixel_ratio(&mut self, dpr: f64) {
        self.device_pixel_ratio = dpr;
        // Every route a new scale takes — `ScaleFactorChanged`, a desktop
        // window re-created by `show_window`, Android's `InitWindow` at a new
        // density, `RinchContext::set_scale_factor` — goes through here
        // (#1770), with what the caller set before it (the surface's size, an
        // embed's new logical size), in one batch: a reader of them runs
        // once. On the desktop the logical size has not moved yet here (the
        // `SurfaceResized` that follows a new scale brings it), so it wakes
        // nothing.
        self.publish_window_state(self.window_facts());
        if let Some(doc) = &self.doc {
            let mut d = doc.borrow_mut();
            let previous = d.tree.device_scale;
            d.set_device_pixel_ratio(dpr as f32);
            // The paint scale itself, not its `f32` rounding: scroll offsets
            // snap to this grid (#1543), and one written on the old grid is
            // put back on it. Nothing to do when the scale is unchanged.
            d.tree.device_scale = dpr;
            if previous != dpr {
                d.tree.resnap_scroll_offsets();
            }
            let changed = previous != dpr && previous > 0.0;
            let doc_key = d.doc_key();
            drop(d);
            // Components that react to a display change (an open
            // `DropdownMenuSub` closes, as Chrome closes its menus) hear it
            // here, with no document borrow held.
            if changed {
                rinch_core::events::notify_display_scale_changed(doc_key);
                // A content-sized document's logical size can move with the
                // scale (borders and text snap to device pixels): measured
                // again, asked for once if it did (#2552).
                self.remeasure_content();
            }
        }
    }

    // ── Embed API helpers ─────────────────────────────────────────────
    // `has_focused_input` / `has_focused_contenteditable` now live in `focus.rs`
    // (repointed at `FocusTarget`, design A9/A10).

    /// Query the computed layout rect of a `GameViewport` component by name.
    ///
    /// Walks the DOM tree looking for a node with attribute
    /// `data-viewport={name}` and returns its absolute layout rect in logical
    /// pixels.  Returns `None` if no matching viewport is found.
    pub fn viewport_rect(&self, name: &str) -> Option<ViewportRect> {
        self.viewport_rect_with_radius(name).map(|(r, _)| r)
    }

    /// Like `viewport_rect`, but also returns the effective border-radius
    /// from the nearest ancestor with overflow clipping + border-radius.
    /// Returns `(rect, [tl, tr, br, bl])` where radii are in logical pixels.
    pub fn viewport_rect_with_radius(&self, name: &str) -> Option<(ViewportRect, [f32; 4])> {
        let doc = self.doc.as_ref()?;
        let d = doc.borrow();
        for (node_id, node) in &d.tree.nodes {
            if node.attributes().get("data-viewport") == Some(name) {
                // Compute absolute position by walking up the parent chain.
                // Also detect orphaned subtrees: if the walk reaches a node with
                // parent=None that isn't the root, this node was removed from the
                // live tree (its ancestor was removed via remove_node).
                // The rect the hole is *punched* at, which is the rect paint
                // cuts out of the clipping ancestors — the game renders into
                // it, so a transformed or `position: fixed` viewport must not
                // report an untransformed layout box (#203). The chain walk
                // below still runs, for the orphan check and the clip radii.
                let (abs_x, abs_y, _, _) = painted_element_box(&d.tree, node_id);
                let mut clip_radii = [0.0_f32; 4];
                let mut connected = false;
                let mut current = Some(node_id);
                while let Some(id) = current {
                    if let Some(n) = d.tree.get(id) {
                        // Check for overflow clipping ancestor with border-radius.
                        // `clips_overflow` is the shared predicate (#324) — this
                        // site used to read `overflow_y` alone, so a hole under
                        // an `overflow-x: clip` ancestor came back square.
                        //
                        // The radii are the **padding**-box ones (#536):
                        // `padding_box_radii` is the same per-corner reduction
                        // `clip_shape` applies for paint, at scale 1.0 since
                        // this walk works in logical px throughout. With no
                        // border this is identical to the plain `resolve()` of
                        // the computed `border-radius` it replaces.
                        //
                        // Both axes, not `clips_overflow()`'s OR (#535): a clip
                        // open on one axis is an infinite strip with no actual
                        // box corner inside it, so `clip_shape` itself hands
                        // back square (all-zero) radii unless both axes clip —
                        // this walk has to agree, or a hole under an
                        // `overflow-x: clip; overflow-y: visible` ancestor
                        // would come back rounded where paint draws it square.
                        let (n_clips_x, n_clips_y) = n.clip_axes();
                        //
                        // The compositor's corner mask is circular, so an
                        // elliptical corner (#977) is handed over as its
                        // smaller radius — a hole that stays inside the shape
                        // paint draws. Exact for circular corners.
                        if clip_radii == [0.0; 4] && n_clips_x && n_clips_y {
                            let r = rinch_dom::paint::padding_box_radii(n, 1.0).circular_within();
                            if r.top_left > 0.0
                                || r.top_right > 0.0
                                || r.bottom_right > 0.0
                                || r.bottom_left > 0.0
                            {
                                clip_radii = [
                                    r.top_left as f32,
                                    r.top_right as f32,
                                    r.bottom_right as f32,
                                    r.bottom_left as f32,
                                ];
                            }
                        }

                        if n.parent.is_none() {
                            // Only connected if this is the actual document root
                            connected = id == d.tree.root_id;
                        }
                        current = n.parent;
                    } else {
                        break;
                    }
                }
                if !connected {
                    continue; // orphaned subtree — skip
                }
                return Some((
                    (abs_x, abs_y, node.layout.width, node.layout.height),
                    clip_radii,
                ));
            }
        }
        None
    }

    /// Whether the viewport named `name` says it is ready to show its content
    /// (`rinch_dom::paint::viewport_ready`, issue #348): the first connected
    /// `data-viewport` node of that name carries no `data-viewport-ready`, or
    /// carries `"true"`. A name no connected node carries answers `true`:
    /// there is no node to say otherwise, and nothing to draw at either.
    pub fn viewport_ready(&self, name: &str) -> bool {
        let Some(doc) = self.doc.as_ref() else {
            return true;
        };
        let d = doc.borrow();
        let tree = &d.tree;
        tree.nodes
            .iter()
            .find(|(node_id, node)| {
                node.attributes().get("data-viewport") == Some(name) && {
                    let mut id = *node_id;
                    while let Some(parent) = tree.get(id).and_then(|n| n.parent) {
                        id = parent;
                    }
                    id == tree.root_id
                }
            })
            .is_none_or(|(_, node)| rinch_dom::paint::viewport_ready(node))
    }

    /// Hand this paint the frames the software backend draws **inline** at
    /// their `data-viewport` nodes — video (#358) and `GameViewport` (#361) —
    /// and name their damage. Call [`Self::clear_viewport_frames`] after
    /// [`Self::build_pixels`].
    ///
    /// The damage is the viewport nodes that delivered a **new** frame
    /// ([`Self::request_repaint`] plus [`Self::mark_viewport_nodes_paint_dirty`])
    /// and the ones that entered or left the frame map or the hole set since
    /// the last paint (`note_viewport_paint_inputs`, #349) — not a full
    /// repaint: a frame painted in paint order is repainted with
    /// whatever sits over it, so a HUD above a game needs no special case to
    /// stay drawn. A viewport in both sets as before, with no new frame, is
    /// not damaged — a hover elsewhere over a paused game does not repaint the
    /// game — but its frame is still installed, so a region that crosses it
    /// for some other reason redraws what was there.
    ///
    /// Installs the hole set too, and always — even an empty one — because
    /// `None` means "every viewport punches", which is the GPU compositor's
    /// rule and not this backend's (#186).
    #[cfg(feature = "windowing")]
    pub fn install_viewport_frames(&mut self, frames: crate::render_surface::ViewportFrames) {
        let crate::render_surface::ViewportFrames {
            frames,
            holes,
            fresh,
            sources,
            ..
        } = frames;
        self.note_viewport_paint_inputs(&frames, &sources, Some(&holes));
        rinch_dom::paint::set_active_viewports(Some(holes));
        if frames.is_empty() {
            return;
        }
        self.mark_fresh_viewports(&fresh);
        rinch_dom::paint::set_viewport_pixels(Some(frames));
    }

    /// The GPU window's half of [`Self::install_viewport_frames`] (#1768): the
    /// frames of the viewports painted **inline** in the scene (video, whose
    /// frames are CPU pixels), and the set of viewports that punch a hole for
    /// a compositor layer (`GameViewport`; `None` is "every viewport punches").
    /// Call [`Self::clear_viewport_frames`] after [`Self::build_scene`].
    #[cfg(feature = "windowing")]
    pub fn install_gpu_viewport_frames(
        &mut self,
        frames: crate::render_surface::ViewportFrames,
        holes: Option<std::collections::HashSet<String>>,
    ) {
        let crate::render_surface::ViewportFrames {
            frames,
            fresh,
            sources,
            ..
        } = frames;
        self.note_viewport_paint_inputs(&frames, &sources, holes.as_ref());
        rinch_dom::paint::set_active_viewports(holes);
        self.mark_fresh_viewports(&fresh);
        if !frames.is_empty() {
            rinch_dom::paint::set_viewport_pixels(Some(frames));
        }
    }

    /// Hand this paint the set of viewports that punch a hole — the GPU
    /// compositor's half of [`Self::install_viewport_frames`], whose frames are
    /// layers under the scene rather than part of it. `None` is "every viewport
    /// punches". Call `rinch_dom::paint::set_active_viewports(None)` after
    /// [`Self::build_scene`].
    ///
    /// A set that differs from the last paint's damages the viewports it
    /// differs in (issue #349): `build_scene` hands back the cached scene
    /// unless something asked for a repaint, and that scene has last paint's
    /// holes cut into it.
    #[cfg(feature = "windowing")]
    pub fn install_viewport_holes(&mut self, holes: Option<std::collections::HashSet<String>>) {
        self.note_viewport_paint_inputs::<()>(
            &Default::default(),
            &Default::default(),
            holes.as_ref(),
        );
        rinch_dom::paint::set_active_viewports(holes);
    }

    /// The damage of the viewports in `fresh`, those that delivered a new
    /// frame since the last paint: each connected node of those names that
    /// is **ready** (`rinch_dom::paint::viewport_ready`) is marked paint-dirty,
    /// and a repaint requested if any was. A node that says it is not ready
    /// shows its own placeholder, not the frame (#348), so a new frame changes
    /// nothing it draws and is no damage (#1400); the write that makes it
    /// ready again names its box, and paint then draws the newest frame.
    #[cfg(feature = "windowing")]
    fn mark_fresh_viewports(&mut self, fresh: &std::collections::HashSet<String>) {
        if fresh.is_empty() {
            return;
        }
        let marked = self.mark_attribute_nodes_paint_dirty_where("data-viewport", |name, node| {
            fresh.contains(name) && rinch_dom::paint::viewport_ready(node)
        });
        if marked {
            self.request_repaint();
        }
    }

    /// Compare the `RenderSurface` ids this paint hands over a frame for (the
    /// keys of `collect_surface_pixels_by_id`'s map, and on the GPU window
    /// the surfaces drawn from their texture too) with the last paint's, and
    /// mark every `data-render-surface` node whose id joined or left
    /// paint-dirty (#1387). An id that leaves (its surface unregistered, or its
    /// buffer emptied, while the node stays mounted) changed what the node
    /// draws, and no DOM write or new frame says so. An unchanged set marks
    /// nothing.
    #[cfg(feature = "windowing")]
    pub(crate) fn note_render_surface_ids(&mut self, ids: std::collections::HashSet<usize>) {
        if ids == self.viewport_inputs.surfaces {
            return;
        }
        let changed: Vec<usize> = ids
            .symmetric_difference(&self.viewport_inputs.surfaces)
            .copied()
            .collect();
        self.mark_surface_nodes_paint_dirty(&changed);
        self.request_repaint();
        self.viewport_inputs.surfaces = ids;
    }

    /// Hand this software paint the `RenderSurface` frames it draws inline,
    /// by `data-render-surface` id (`collect_surface_pixels_by_id`), and name
    /// their damage: every surface in the map (marked here, at collect time:
    /// the collector has just cleared `needs_redraw`), and every id that
    /// joined or left the map since the last paint
    /// (`Self::note_render_surface_ids`, #1387). Undo with
    /// `rinch_dom::paint::set_surface_pixels(None)` after the paint.
    #[cfg(feature = "windowing")]
    pub fn install_surface_pixels(
        &mut self,
        pixels: std::collections::HashMap<usize, rinch_dom::paint::SurfacePixelData>,
    ) {
        self.note_render_surface_ids(pixels.keys().copied().collect());
        if pixels.is_empty() {
            return;
        }
        self.request_repaint();
        let ids: Vec<usize> = pixels.keys().copied().collect();
        self.mark_surface_nodes_paint_dirty(&ids);
        rinch_dom::paint::set_surface_pixels(Some(pixels));
    }

    /// Compare the viewport inputs this paint is about to use with the last
    /// paint's, and mark every viewport node whose inputs differ paint-dirty
    /// (issue #349).
    ///
    /// A viewport that gained or lost its frame, or started or stopped
    /// punching, draws something else although no DOM write and no new frame
    /// says so: a surface that unregisters while its node stays in the
    /// document is the plain case. What is marked is those nodes, so the
    /// frame stays a partial one, and the damage is each node's painted box,
    /// clipped as any node's is. That covers the frame and the hole alike:
    /// since #1866 the hole is the node clearing its own box when paint
    /// reaches it, through its clip chain and transform, so it lies inside
    /// that box (it used to be cut out of ancestor backgrounds at the
    /// untransformed rect, outside the damage, #1386).
    ///
    /// A change between `None` and a set marks every viewport node, whether or
    /// not its own hole changed. An unchanged set (every ordinary frame)
    /// allocates and marks nothing.
    #[cfg(feature = "windowing")]
    fn note_viewport_paint_inputs<V>(
        &mut self,
        frames: &std::collections::HashMap<String, V>,
        sources: &std::collections::HashMap<String, usize>,
        holes: Option<&std::collections::HashSet<String>>,
    ) {
        let prev = &self.viewport_inputs;
        let same_frames = frames.len() == prev.frames.len()
            && frames
                .keys()
                .all(|n| prev.frames.get(n) == Some(&sources.get(n).copied()));
        if same_frames && prev.holes.as_ref() == holes {
            return;
        }

        let mut prev = std::mem::take(&mut self.viewport_inputs);
        let now_frames: std::collections::HashMap<String, Option<usize>> = frames
            .keys()
            .map(|n| (n.clone(), sources.get(n).copied()))
            .collect();
        // `None` is every viewport, so a change to or from it can move any.
        let every = prev.holes.is_some() != holes.is_some();
        // A name that joined, left, or now shows another surface's frame.
        let mut changed: Vec<&str> = now_frames
            .iter()
            .filter(|(n, id)| prev.frames.get(*n) != Some(id))
            .map(|(n, _)| n.as_str())
            .chain(
                prev.frames
                    .keys()
                    .filter(|n| !now_frames.contains_key(*n))
                    .map(String::as_str),
            )
            .collect();
        if let (Some(before), Some(now)) = (&prev.holes, holes) {
            changed.extend(now.symmetric_difference(before).map(String::as_str));
        }
        if every {
            self.mark_attribute_nodes_paint_dirty("data-viewport", |_| true);
        } else {
            self.mark_attribute_nodes_paint_dirty("data-viewport", |v| changed.contains(&v));
        }
        self.request_repaint();
        self.viewport_inputs = ViewportPaintInputs {
            frames: now_frames,
            holes: holes.cloned(),
            surfaces: std::mem::take(&mut prev.surfaces),
        };
    }

    /// Undo [`Self::install_viewport_frames`] once the frame is painted.
    #[cfg(feature = "windowing")]
    pub fn clear_viewport_frames() {
        rinch_dom::paint::set_active_viewports(None);
        rinch_dom::paint::set_viewport_pixels(None);
    }

    /// Mark every `data-viewport` node whose name is in `names` paint-dirty.
    ///
    /// The software backend paints video and `GameViewport` frames **inline**
    /// now (issues #358, #361), which puts them under the dirty-region cache — and a node that is not in
    /// `paint_dirty_nodes` is skipped when a region is in force. A video would
    /// therefore freeze on screen the moment any *other* node dirtied a small
    /// region, and one always does: the video controls' own timestamp ticks
    /// once a second, dirtying a text run outside the video's box.
    ///
    /// The marking has to happen at *collect* time, in the shell, not inside
    /// `build_pixels`: the frame collectors clear `needs_redraw` on their way
    /// past, so by the time `build_pixels` runs there is nothing left to ask.
    /// See [`Self::mark_surface_nodes_paint_dirty`], the `RenderSurface` half
    /// of the same job.
    pub fn mark_viewport_nodes_paint_dirty(&mut self, names: &[&str]) {
        if names.is_empty() {
            return;
        }
        self.mark_attribute_nodes_paint_dirty("data-viewport", |value| names.contains(&value));
    }

    /// The damage of `fresh` surfaces (those that drew a new GPU frame since
    /// the last paint): every one the window does **not** composite split
    /// (`split`, #1865) is marked paint-dirty and a repaint requested; a split
    /// one is composited from the kept slices with no repaint. `stale` (split
    /// surfaces whose texture changed size under their slice) are damage
    /// whatever they drew, so the frame splits them again.
    pub fn mark_fresh_surfaces(&mut self, fresh: &[usize], split: &[usize], stale: &[usize]) {
        let mut damaged: Vec<usize> = fresh
            .iter()
            .copied()
            .filter(|id| !split.contains(id))
            .collect();
        for id in stale {
            if !damaged.contains(id) {
                damaged.push(*id);
            }
        }
        if !damaged.is_empty() {
            self.request_repaint();
            self.mark_surface_nodes_paint_dirty(&damaged);
        }
    }

    /// The `RenderSurface` half of the same problem, by `data-render-surface`
    /// id.
    ///
    /// An inline `RenderSurface` is subject to the dirty-region cache for
    /// exactly the reason an inline video is, and `build_pixels` never covered
    /// it: the block that asked `is_surface_dirty_by_id` ran *after* the frame
    /// collectors had already cleared `needs_redraw`, so it marked nothing.
    /// Surfaces only kept moving because nothing else marked anything either
    /// and `compute_dirty_region` fell back to a full repaint — the moment any
    /// other node dirties a small region (a blinking caret, a ticking clock)
    /// the surface's subtree is pruned and its last frame freezes on screen.
    /// Marking at collect time, before the flags are cleared, is what fixes it.
    pub fn mark_surface_nodes_paint_dirty(&mut self, ids: &[usize]) {
        if ids.is_empty() {
            return;
        }
        self.mark_attribute_nodes_paint_dirty("data-render-surface", |value| {
            value.parse::<usize>().is_ok_and(|id| ids.contains(&id))
        });
    }

    /// Mark every **connected** node whose `attr` value satisfies `matches`.
    ///
    /// The connectivity walk is the same one `viewport_rect_with_radius` does
    /// and for the same reason: a removed subtree can outlive its removal in
    /// the node arena, and an orphan's summed layout offsets describe a rect
    /// that is nowhere in particular. Marking one dirty would union that
    /// phantom rect into every frame's dirty region — cheap to avoid, and
    /// impossible to reason about once it happens.
    fn mark_attribute_nodes_paint_dirty(&mut self, attr: &str, matches: impl Fn(&str) -> bool) {
        self.mark_attribute_nodes_paint_dirty_where(attr, |value, _| matches(value));
    }

    /// [`Self::mark_attribute_nodes_paint_dirty`] with the node itself in the
    /// predicate. Returns whether it marked any.
    fn mark_attribute_nodes_paint_dirty_where(
        &mut self,
        attr: &str,
        matches: impl Fn(&str, &rinch_dom::Node) -> bool,
    ) -> bool {
        let Some(doc) = self.doc.as_ref() else {
            return false;
        };
        let mut d = doc.borrow_mut();
        let dirty: Vec<_> = {
            let tree = &d.tree;
            let root = tree.root_id;
            tree.nodes
                .iter()
                .filter_map(|(node_id, node)| {
                    if !matches(node.attributes().get(attr)?, node) {
                        return None;
                    }
                    let mut connected = false;
                    let mut current = Some(node_id);
                    while let Some(id) = current {
                        let n = tree.get(id)?;
                        if n.parent.is_none() {
                            connected = id == root;
                            break;
                        }
                        current = n.parent;
                    }
                    connected.then_some(node_id)
                })
                .collect()
        };
        let marked = !dirty.is_empty();
        d.tree.damage.paint_dirty_nodes.extend(dirty);
        marked
    }

    /// Find the clip rect for a viewport by intersecting ALL overflow-clipping
    /// ancestors in the parent chain.
    ///
    /// Returns the absolute rect `(x, y, w, h)` that is the intersection of
    /// every ancestor with `overflow: hidden/scroll/auto/clip`. Returns `None`
    /// if there are no clipping ancestors.
    pub fn viewport_clip_rect(&self, name: &str) -> Option<ViewportRect> {
        // How far an ancestor's clip is extended past its own box on an axis
        // whose `overflow` computes to `visible` (#535) — same magnitude as
        // `rinch_dom::paint::clip::AXIS_UNBOUNDED`, which this cannot
        // reference directly (it is `pub(crate)` to `rinch-dom`).
        const VIEWPORT_CLIP_AXIS_UNBOUNDED: f32 = 1.0e7;
        let doc = self.doc.as_ref()?;
        let d = doc.borrow();
        for (_node_id, node) in &d.tree.nodes {
            // Skip orphaned nodes
            if node.parent.is_none() {
                continue;
            }
            if node.attributes().get("data-viewport") != Some(name) {
                continue;
            }

            // Helper: where a clipping ancestor is painted. Paint clips against
            // that box, so the intersection has to be taken there (#203).
            let abs_pos = |id: u64| -> (f32, f32) {
                let (x, y, _, _) = painted_element_box(&d.tree, id);
                (x, y)
            };

            // Walk ALL ancestors and intersect their clip rects
            let mut result: Option<(f32, f32, f32, f32)> = None; // x1, y1, x2, y2
            let mut current = node.parent;
            while let Some(id) = current {
                let Some(n) = d.tree.get(id) else { break };
                // The shared clip predicate (#324): this walk and the paint
                // bracket it is standing in for must agree about which
                // ancestors clip, or a viewport hole is cut to a rect the
                // painter never clipped to. And the shared shape (#536): the
                // bracket clips to the **padding** box, so this intersection
                // insets by the same `padding_box_insets` paint's `clip_shape`
                // does, or a hole under a bordered clipping ancestor would be
                // cut a border-width too large on each side.
                //
                // Per axis (#535), matching `clip_shape`: an ancestor clipping
                // on only one axis (`overflow-x: clip; overflow-y: visible`)
                // must not narrow the other — left unbounded by
                // `VIEWPORT_CLIP_AXIS_UNBOUNDED` rather than cut at its edge.
                let (clip_x, clip_y) = n.clip_axes();
                if clip_x || clip_y {
                    let (ax, ay) = abs_pos(id);
                    let (left, top, right, bottom) = rinch_dom::paint::padding_box_insets(n);
                    let (x1, x2) = if clip_x {
                        (ax + left, ax + n.layout.width - right)
                    } else {
                        (-VIEWPORT_CLIP_AXIS_UNBOUNDED, VIEWPORT_CLIP_AXIS_UNBOUNDED)
                    };
                    let (y1, y2) = if clip_y {
                        (ay + top, ay + n.layout.height - bottom)
                    } else {
                        (-VIEWPORT_CLIP_AXIS_UNBOUNDED, VIEWPORT_CLIP_AXIS_UNBOUNDED)
                    };
                    result = Some(match result {
                        None => (x1, y1, x2, y2),
                        Some((rx1, ry1, rx2, ry2)) => {
                            (rx1.max(x1), ry1.max(y1), rx2.min(x2), ry2.min(y2))
                        }
                    });
                }
                current = n.parent;
            }

            return result.map(|(x1, y1, x2, y2)| {
                let w = x2 - x1;
                let h = y2 - y1;
                if w > 0.0 && h > 0.0 {
                    (x1, y1, w, h)
                } else {
                    // Fully clipped — return zero-area rect
                    (0.0, 0.0, 0.0, 0.0)
                }
            });
        }
        None
    }

    /// Find all DOM nodes with `data-render-surface` and return their surface
    /// IDs and frame boxes: the painted box's top-left in logical window px,
    /// and the size a frame needs to fill its content box sharply — the
    /// content box (inside border and padding, where paint draws the frame)
    /// times the composed transform's scale along each axis (#1768). Not the
    /// painted bounding box: under `rotate(90deg)` that is the box turned on
    /// its side, and a frame of that shape drawn into the (untransformed) box
    /// was letterboxed. Under `scale(2)` both are twice the layout size.
    ///
    /// Independent of the surface registry — surfaces that are still in the
    /// DOM get layout updates even if the registry was temporarily cleared by
    /// a reactive scope rebuild.
    pub fn all_surface_layout_rects(&self) -> Vec<(usize, ViewportRect)> {
        let doc = match self.doc.as_ref() {
            Some(d) => d,
            None => return Vec::new(),
        };
        let d = doc.borrow();
        let mut results = Vec::new();
        for (node_id, node) in &d.tree.nodes {
            if node.parent.is_none() {
                continue;
            }
            if let Some(id_str) = node.attributes().get("data-render-surface") {
                // Only a surface in the document has a box: one inside a
                // detached subtree keeps a parent but is shown nowhere (#1768).
                if !connected(&d.tree, node_id) {
                    continue;
                }
                let surface_id: usize = match id_str.parse() {
                    Ok(id) => id,
                    Err(_) => continue,
                };
                // The painted box's origin (#203), and the layout size scaled
                // by the transform along each axis.
                let (abs_x, abs_y, _, _) = painted_element_box(&d.tree, node_id);
                let (_, _, t) = rinch_dom::paint::compute_absolute_position_and_transform(
                    &d.tree, node_id, 1.0,
                );
                let [a, b, c, dd, _, _] = t.as_coeffs();
                let (l, t, r, bottom) = rinch_dom::paint::content_box_insets(node);
                let (w, h) = (
                    (node.layout.width - l - r).max(0.0) * a.hypot(b) as f32,
                    (node.layout.height - t - bottom).max(0.0) * c.hypot(dd) as f32,
                );
                results.push((surface_id, (abs_x, abs_y, w, h)));
            }
        }
        results
    }

    /// Tell every `RenderSurface` in the document its painted box (top-left in
    /// logical px, size in physical px at `scale`), and returns their ids. What
    /// the desktop paints and an embedded context's scene run before the render
    /// callbacks (#1768).
    ///
    /// `forget_absent` also zeroes the size of every other registered inline
    /// surface, so its render callback is not run and a continuous one stops
    /// asking for frames while it is shown nowhere. Only for a host that runs
    /// every registered surface's callback (the desktop window): the registry
    /// is per thread, and an embedded context sharing the thread with another
    /// would zero that one's surfaces; it runs its own ids instead.
    pub fn update_render_surface_layouts(&mut self, scale: f32, forget_absent: bool) -> Vec<usize> {
        use crate::render_surface as rs;
        let mut ids = Vec::new();
        for (surface_id, rect) in self.all_surface_layout_rects() {
            rs::update_layout_rect_by_id(
                surface_id,
                rect.0,
                rect.1,
                (rect.2 * scale) as u32,
                (rect.3 * scale) as u32,
            );
            ids.push(surface_id);
        }
        #[cfg(any(feature = "windowing", feature = "embed"))]
        if forget_absent {
            let gone: Vec<usize> = self
                .laid_out_surfaces
                .iter()
                .copied()
                .filter(|id| !ids.contains(id))
                .collect();
            rs::forget_inline_surface_sizes(&gone);
        }
        #[cfg(not(any(feature = "windowing", feature = "embed")))]
        let _ = forget_absent;
        self.laid_out_surfaces.clone_from(&ids);
        ids
    }

    /// The surfaces this app's window shows, laid out for this paint (#2416):
    /// its `RenderSurface` components ([`Self::update_render_surface_layouts`],
    /// forgetting the size of one that left), and the named viewports (video,
    /// `GameViewport`) with a node in its document. What a desktop window's
    /// paint collects frames from and runs the render callbacks of; another
    /// window's are its own paint's.
    #[cfg(feature = "windowing")]
    pub(crate) fn window_surface_ids(&mut self, scale: f32) -> Vec<usize> {
        let mut ids = self.update_render_surface_layouts(scale, true);
        for (id, name) in crate::render_surface::viewport_surfaces() {
            if self.viewport_rect(&name).is_some() && !ids.contains(&id) {
                ids.push(id);
            }
        }
        ids
    }

    pub fn surface_layout_rect(&self, surface_id: usize) -> Option<ViewportRect> {
        let doc = self.doc.as_ref()?;
        let d = doc.borrow();
        let id_str = surface_id.to_string();
        for (node_id, node) in &d.tree.nodes {
            // Skip orphaned nodes
            if node.parent.is_none() {
                continue;
            }
            if node.attributes().get("data-render-surface") == Some(&id_str) {
                return Some(painted_element_box(&d.tree, node_id));
            }
        }
        None
    }
}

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

impl Drop for RinchApp {
    /// Dispose the document if it is still here, and so forget it in every
    /// registry keyed by document (#2797). For an app dropped undisposed (an
    /// embed `RinchContext`, Android's app, the desktop main window at the end
    /// of the event loop) this is the document's teardown. Done here rather
    /// than left to the fields' drop, which comes after this function, its
    /// cleanups run as the document's code and before the sweep, so what they
    /// register is swept too. A window the shell closed was disposed already,
    /// and this does nothing.
    fn drop(&mut self) {
        self.spelling.shut_down();
        if self.doc.is_some() || self._render_scope.is_some() || self.component.is_some() {
            self.dispose_document();
        }
    }
}

/// Whether `node_id` hangs from the document's root.
fn connected(tree: &rinch_dom::node::NodeTree, node_id: u64) -> bool {
    let mut current = Some(node_id);
    while let Some(id) = current {
        if id == tree.root_id {
            return true;
        }
        current = tree.nodes.get(id).and_then(|n| n.parent);
    }
    false
}
