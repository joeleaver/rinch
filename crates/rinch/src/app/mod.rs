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
mod select_keyboard_434_tests;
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
pub(crate) use hit_testing::*;
pub use smooth_wheel::set_smooth_wheel_scroll_default;
pub use text_context_menu::{
    TextContextMenuPresentation, TextEditAction, TextEditState, TextSpelling,
};
pub use title_tooltip::{TITLE_TOOLTIP_DELAY, set_title_tooltips_default};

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

/// `ReRender` native events queued to the desktop event loop for no counted
/// document (sent from outside any document, or from another thread),
/// process-wide and monotonic. Bumped by the shell's `send_native_event`; one
/// sent by a document this thread counts is that document's
/// ([`count_doc_rerender`], #2798). Folded into a frame's
/// `rerender_events_queued` by [`RinchApp::end_perf_frame`] when the thread
/// has one document, else into the pass's (`window_perf::end_pass`).
pub(crate) static RERENDER_EVENTS_QUEUED: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

rinch_core::doc_keyed! {
    /// `ReRender` events each counted document of this thread queued (#2798).
    static DOC_RERENDERS: rinch_core::DocMap<u64> = rinch_core::DocMap::new();
}

thread_local! {
    /// The work under no counted document (the reactive runtime's, and
    /// [`RERENDER_EVENTS_QUEUED`]) already folded into a frame or a pass
    /// line, so each unit of it is counted once (#2798).
    static UNATTRIBUTED_SEEN: std::cell::Cell<(rinch_core::reactive::ReactiveCounters, u64)> =
        std::cell::Cell::new(Default::default());
}

/// Count one queued `ReRender` for the document `doc` names. A document this
/// thread counts takes it; anything else (no document, a document of another
/// thread or one nobody counts) is the pass's, in [`RERENDER_EVENTS_QUEUED`].
#[cfg_attr(not(feature = "windowing"), allow(dead_code))]
pub(crate) fn count_doc_rerender(doc: Option<u64>) {
    // The entry is made at the mount (`count_doc_rerenders`), which joins
    // the registry to the sweep's inventory; this only bumps it.
    if let Some(doc) = doc
        && DOC_RERENDERS
            .try_with_mut(|m| m.get_mut(doc).map(|n| *n += 1))
            .flatten()
            .is_some()
    {
        return;
    }
    RERENDER_EVENTS_QUEUED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// Count document `doc`'s `ReRender`s on their own from now on (its mount).
fn count_doc_rerenders(doc: u64) {
    if doc != 0 {
        DOC_RERENDERS.with_mut(|m| {
            m.get_or_insert_with(doc, || 0);
        });
    }
}

/// The `ReRender`s document `doc` has queued since it was counted.
fn doc_rerenders(doc: u64) -> u64 {
    DOC_RERENDERS
        .try_with(|m| m.get(doc).copied())
        .flatten()
        .unwrap_or(0)
}

/// The work under no counted document since it was last taken: effect runs,
/// signal writes and `ReRender`s, in that order. Taken by the frame of a
/// thread's only document, else by the pass line.
pub(crate) fn take_unattributed_perf() -> [(rinch_dom::perf::Counter, u64); 3] {
    use rinch_dom::perf::Counter;
    let now = (
        rinch_core::reactive::unattributed_reactive_counters(),
        RERENDER_EVENTS_QUEUED.load(std::sync::atomic::Ordering::Relaxed),
    );
    let (seen, rerender_seen) = UNATTRIBUTED_SEEN.with(|c| c.replace(now));
    [
        (
            Counter::EffectRuns,
            now.0.effect_runs.wrapping_sub(seen.effect_runs),
        ),
        (
            Counter::SignalNotifies,
            now.0.signal_notifies.wrapping_sub(seen.signal_notifies),
        ),
        (
            Counter::RerenderEventsQueued,
            now.1.wrapping_sub(rerender_seen),
        ),
    ]
}

/// Whether the work under no counted document belongs on a document's own
/// frame: when the thread counts at most one document, that document and the
/// thread are the same, and its line reads as the thread's (#2798).
fn unattributed_is_the_documents() -> bool {
    rinch_core::reactive::counted_doc_count() <= 1
}

/// Held by every test that writes [`RERENDER_EVENTS_QUEUED`] and asserts an
/// exact delta on it, so two such tests on different threads of one test
/// binary cannot land inside each other's window.
#[cfg(all(test, any(feature = "windowing", feature = "android")))]
pub(crate) static RERENDER_EVENTS_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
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

/// What [`RinchApp::frame_damage`] decided a frame repaints.
#[cfg(software_shell)]
struct FrameDamage {
    /// Why it repaints in full, or `None` for a frame limited to `damage`.
    full: Option<rinch_dom::perf::FullRepaintReason>,
    /// The device-pixel rects it repaints, when `full` is `None`.
    damage: rinch_dom::paint::DamageRegion,
    ghost_now: Option<peniko::kurbo::Rect>,
    inspect_now: Option<peniko::kurbo::Rect>,
    tooltip_now: Option<peniko::kurbo::Rect>,
    /// Each change's rects with the node that paints them (#1865 S4), when
    /// asked for and the frame is partial; `None` otherwise, or when a change
    /// was not attributed to any rect (`repaint_unattributed`).
    #[cfg_attr(not(all(feature = "gpu-renderer", software_shell)), allow(dead_code))]
    by_node: Option<Vec<rinch_dom::paint::NodeDamage>>,
}

/// The split-layer paint state of a window (#1865); see [`RinchApp`]'s `split`.
#[cfg(all(feature = "gpu-renderer", software_shell))]
#[derive(Default)]
struct SplitPaint {
    enabled: bool,
    kept: Vec<(usize, peniko::kurbo::Rect)>,
    /// What each kept surface holds, for the memory cap (D6), in the order
    /// the surfaces were split.
    costs: Vec<crate::shell::split_frame::SliceCost>,
    /// Each kept surface's element ink (`SurfaceSlice::ink`): damage that
    /// meets it paints the surface, and so splits it, again.
    ink: std::collections::HashMap<usize, peniko::kurbo::Rect>,
    /// Where sliced paints last found each surface, split or blocked: the
    /// region a frame that may split one adds before it paints (#2511).
    seen: split_seen::SeenSurfaces,
    /// Paint passes, for the tests (#1899 review: the fallback must stay a
    /// safety net).
    #[cfg(test)]
    passes: u32,
    change: Option<crate::shell::split_frame::SplitChange>,
    suspended: u32,
    /// The surfaces refused for the memory cap (D6), the window size they
    /// were refused at, and how many frames until they are tried again.
    capped: Vec<usize>,
    capped_at: (u32, u32),
    capped_frames: u32,
    /// The loop guard has logged its error (once per window).
    cap_guard_logged: bool,
    /// Frames painted again for the cap, for the tests.
    #[cfg(test)]
    cap_repaints: u32,
    /// The last frame built ([`RinchApp::last_gpu_frame`]).
    last_kind: Option<GpuFrameKind>,
}

/// Frames splitting stays off after a slice is tainted (D5a): the frame is
/// painted again with its surfaces in the scene, and the next attempt is this
/// many frames later.
#[cfg(all(feature = "gpu-renderer", software_shell))]
pub(crate) const SPLIT_TAINT_FRAMES: u32 = 120;

/// Frames a surface refused for the memory cap (D6) stays in the scene
/// before it is tried again, unless the window's size or its other split
/// surfaces change first. A retry that still does not fit paints its frame
/// twice, once every this many frames.
#[cfg(all(feature = "gpu-renderer", software_shell))]
const SPLIT_CAP_RETRY_FRAMES: u32 = 120;

/// `r` without `k` (both `(x, y, width, height)` in device pixels): up to four
/// rects, the bands above and below `k`, and its left and right within them.
#[cfg(all(feature = "gpu-renderer", software_shell))]
fn subtract_px(r: (u32, u32, u32, u32), k: (u32, u32, u32, u32)) -> Vec<(u32, u32, u32, u32)> {
    let (rx1, ry1) = (r.0 + r.2, r.1 + r.3);
    let (kx1, ky1) = (k.0 + k.2, k.1 + k.3);
    if k.0 >= rx1 || kx1 <= r.0 || k.1 >= ry1 || ky1 <= r.1 {
        return vec![r];
    }
    let mut out = Vec::new();
    if k.1 > r.1 {
        out.push((r.0, r.1, r.2, k.1 - r.1));
    }
    if ky1 < ry1 {
        out.push((r.0, ky1, r.2, ry1 - ky1));
    }
    let (my0, my1) = (r.1.max(k.1), ry1.min(ky1));
    if k.0 > r.0 {
        out.push((r.0, my0, k.0 - r.0, my1 - my0));
    }
    if kx1 < rx1 {
        out.push((kx1, my0, rx1 - kx1, my1 - my0));
    }
    out
}

/// What [`RinchApp::build_gpu_frame`] painted, before it borrows the scene.
#[cfg(all(feature = "gpu-renderer", software_shell))]
#[derive(Clone)]
enum GpuFrameKind {
    Unchanged,
    Full,
    Partial {
        size: (u32, u32),
        rects: Vec<(u32, u32, u32, u32)>,
    },
}

/// What [`RinchApp::build_gpu_frame`] hands the desktop GPU renderer (#1718).
#[cfg(all(feature = "gpu-renderer", software_shell))]
pub enum GpuFrame<'a> {
    /// Nothing on screen changed: the UI texture already holds this frame.
    Unchanged,
    /// The whole surface, as [`RinchApp::build_scene`] encodes it.
    Full(&'a Scene),
    /// Only `rects` changed. `scene` holds what touches them, to be rendered
    /// into a target at least `size` (it reaches from the surface's origin to
    /// the far corner of the damage) whose pixels under each rect replace the
    /// UI texture's.
    Partial {
        scene: &'a Scene,
        size: (u32, u32),
        /// Integer device-pixel rects `(x, y, w, h)` inside the surface.
        rects: Vec<(u32, u32, u32, u32)>,
    },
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

/// How many extra layouts one frame gives bounds-signal subscribers' writes
/// (`RinchApp::settle_bounds_writes`).
const BOUNDS_SETTLE_PASSES: usize = 3;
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
            file_hover_target: None,
            #[cfg(feature = "windowing")]
            file_drag: None,
            inspect_highlight: None,
            title_tooltip: Default::default(),
            smooth_wheel: Default::default(),
            animation_clock: Default::default(),
            devtools_keys: Default::default(),
            key_down_unused: false,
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
        if self.drain_focus_requests(false) {
            self.drain_pending_text_selection();
        }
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

    // ── Layout / repaint ─────────────────────────────────────────────────

    /// Run the post-layout overlay pass for mounted editors (from an input handler,
    /// where a selection-only change doesn't dirty the document) and, if any overlay
    /// moved, schedule a repaint. A dirty-region repaint, not a full one: the
    /// overlays' style writes dirty them, the next resolve lays them out, and
    /// `prev_layout` still names the box each was last *painted* in however many
    /// resolves land first (`NodeTree::consume_paint_dirty`), so the region clears
    /// the old caret as well as drawing the new one. This used to throw the whole
    /// previous frame away on every keystroke, because the layout pass overwrote
    /// that old rect.
    ///
    /// A caret that owes a scroll (a local edit or selection move — the handle's
    /// `ScrollGate`) also queues a `scroll_into_view` on itself. It is
    /// deliberately **not** applied here: this runs straight out of an input
    /// handler, so the caret overlay's style has just been rewritten and its
    /// layout is stale — measuring it now would scroll to where the caret *was*.
    /// The repaint this schedules resolves layout and drains the queue one frame
    /// later, with the caret's real box.
    #[cfg(feature = "windowing")]
    pub(crate) fn refresh_editor_overlays(&mut self) {
        if crate::editor::update_all_carets(Some(self.doc_key()), self.focused_editor_id()) {
            self.scene_dirty = true;
        }
    }

    /// Re-resolve layout after signal changes. Returns `true` if a redraw
    /// is needed.
    pub fn resolve_and_repaint(&mut self, viewport_width: f32, viewport_height: f32) -> bool {
        self.drag_layout_owed = false;
        // Fonts installed since the scan (#2486): rebuilt before anything
        // resolves, so this frame lays out with them.
        let fonts_adopted = self.adopt_refreshed_system_fonts();
        // The reduced-motion preference changed (#2209): this sets the
        // document's styles dirty, so the frame does not short-circuit.
        self.adopt_reduced_motion();
        let Some(doc) = self.doc.clone() else {
            return false;
        };
        let doc = &doc;
        // Whether a change of the document is in this layout, for a
        // content-sized one's guard (#2552). Nothing outside the mode.
        self.note_content_sized_layout();

        // A `value` write to the focused input from outside any keystroke — a
        // click handler, a menu, a timer — is adopted here (issue #238); a
        // string compare when nothing was written.
        self.adopt_focused_input_value_from_dom();
        // Fields that left the document, or stopped (or started again) being
        // spellchecked (#2862); nothing when no field was ever checked.
        self.spell_frame();

        // A programmatic `selected`/`value` write made while a native
        // `<select>`'s popup is open moves the highlight to match (issue
        // #757's "vice versa") — a no-op when no popup is open or nothing
        // moved the resolved selection since the popup opened.
        self.sync_open_select_highlight_from_dom();

        // Check if theme CSS has changed (e.g. primary color or dark mode toggled)
        #[allow(unused_assignments, unused_mut)]
        let mut theme_changed = false;
        #[cfg(feature = "theme")]
        {
            let key = self.theme_key();
            theme_changed = self.theme_change_owed();

            if theme_changed {
                self.last_theme_key = Some(key);
                if let Some(theme) = self.effective_theme().filter(|t| !t.is_empty()) {
                    let mut d = doc.borrow_mut();
                    d.update_theme_variables(&theme.head);
                    // The same sheets keep the installed ones, parsed once:
                    // they read the theme through its custom properties.
                    d.set_component_sheets(theme.components);
                    d.recompute_all_styles_full();
                }
                // Force full repaint — recompute_all_styles_full() updates computed
                // styles but doesn't populate paint_dirty_nodes, so the software
                // renderer's dirty region optimization would skip most of the screen.
                #[cfg(software_shell)]
                self.invalidate_previous_frame(rinch_dom::perf::FullRepaintReason::Theme);
            }
        }

        // New-editor block virtualization (design A3, phase 1) — run BEFORE the
        // short-circuit. Creating a window (or moving the materialized range) sets
        // the document's style/layout dirty flags, so this frame won't short-circuit
        // and the resolve below applies the collapse. A selection-only first
        // interaction otherwise never triggers the initial collapse.
        #[cfg(feature = "windowing")]
        {
            let focused = self.focused_editor_id();
            let mut d = doc.borrow_mut();
            crate::editor::virtualization_pre_layout(&mut d, focused);
        }

        // Short-circuit when nothing needs resolving — avoids redundant tree walks
        // when a ReRender event arrives after the drag handler already resolved.
        //
        // Some work needs resolving with no node dirty, and the test below
        // names each: a theme change, a refreshed system-font scan (#2486,
        // which leaves only `layout_dirty`), an owed editor overlay pass, a queued
        // `scroll_into_view` / `scroll_to_fraction` (`has_owed_scroll`,
        // drained by `apply_scroll_into_view` below — #1145), and a finished
        // image decode: the decoding thread cannot know which nodes carry that
        // `src`, so it queues the result and leaves the matching to
        // `resolve_layout`'s `drain_pending_images`. Returning early here means
        // that drain never happens, and an `<img>` loaded into an otherwise
        // idle screen keeps the 0x0 intrinsic size it was created with — laid
        // out as nothing and painted as nothing. Found while showing a
        // rasterised PDF page from local storage, where the app is completely
        // still between the tap that starts the import and the picture that is
        // supposed to appear.
        {
            let d = doc.borrow();
            if d.tree.invalidation.dirty_nodes.is_empty()
                && !d.tree.invalidation.styles_dirty
                && !theme_changed
                && !fonts_adopted
                && !rinch_dom::image_cache::has_pending(d.doc_key())
                && d.tree.images.pending_img_errors.is_empty()
                && !self.has_owed_editor_overlay_pass()
                && !Self::has_owed_scroll(&d)
                && !d.tree.has_deferred_minify()
            {
                return false;
            }
        }

        // Resolve layout
        {
            let mut d = doc.borrow_mut();
            // Pictures the last paint could not afford to filter (#2456) are
            // this frame's damage, as a DOM write before it would be.
            d.tree.drain_deferred_minify();
            let _ = d.take_dirty_nodes();
            d.resolve_layout(viewport_width, viewport_height);
        }

        self.after_layout(doc, viewport_width, viewport_height);

        // Refresh element-bounds signals against the freshly-computed layout,
        // and lay out again what their subscribers wrote.
        self.refresh_bounds_signals();
        self.settle_bounds_writes(viewport_width, viewport_height);
        // A read-only selection follows text that changed under it.
        self.refresh_text_selection();

        self.scene_dirty = true;

        true
    }

    /// What follows a layout in a frame, before the bounds are published:
    /// owed scrolls, the editor's virtualization and overlay passes (which may
    /// lay out again), and the scroll events for offsets the layout clamped.
    /// Shared by the frame's layout and every [`Self::settle_bounds_writes`]
    /// pass, so a layout a bounds subscriber caused leaves no caret, selection
    /// or margin anchor measured against the one before it.
    #[cfg_attr(not(feature = "windowing"), allow(unused_variables))]
    fn after_layout(
        &mut self,
        doc: &Rc<RefCell<RinchDocument>>,
        viewport_width: f32,
        viewport_height: f32,
    ) {
        // Apply deferred scroll-into-view now that layout is fresh
        self.apply_scroll_into_view();

        // New-editor block virtualization (design A3, phase 2): cache measured
        // heights and re-verify the materialized range with fresh positions, re
        // laying out once if a big scroll jump changed it. Before the caret pass so
        // the caret reads post-virtualization geometry.
        #[cfg(feature = "windowing")]
        {
            let focused = self.focused_editor_id();
            let mut d = doc.borrow_mut();
            crate::editor::virtualization_post_layout(
                &mut d,
                focused,
                viewport_width,
                viewport_height,
            );
        }

        // New-editor phase 2 (design A3): render each mounted editor's caret from
        // its selection now that layout geometry is fresh. If an overlay (caret /
        // selection / node-outline) actually moved, re-resolve so its new
        // transform is in its computed style. The overlays are placed by a
        // `transform` (#906), so for a pure move this resolve cascades them and
        // skips Taffy (`layout_skipped_paint_only`); only a changed overlay
        // *size* (a selection rect's width, a caret on a taller line) reaches
        // layout. The dirty region then covers the overlay's old
        // rect as well as its new one: this second resolve does not overwrite
        // `prev_layout`, which only the consuming paint advances
        // (`NodeTree::consume_paint_dirty`). It used to, and every keystroke
        // repainted the whole window to hide the ghost that left.
        #[cfg(feature = "windowing")]
        if crate::editor::update_all_carets(Some(self.doc_key()), self.focused_editor_id()) {
            {
                let mut d = doc.borrow_mut();
                let _ = d.take_dirty_nodes();
                d.resolve_layout(viewport_width, viewport_height);
            }
            // A caret that owes a scroll — after a local edit or selection move;
            // `EditorHandle::update_caret` decides, and queues a
            // `scroll_into_view` on the caret overlay. The drain at the top of
            // this frame ran *before* the caret pass, so without this the request
            // would sit in the queue until some later relayout happened to come
            // along. The re-resolve just above is what makes it safe to apply here:
            // the caret's box is current, which is exactly what
            // `apply_scroll_into_view` measures.
            self.apply_scroll_into_view();
            self.scene_dirty = true;
        }

        // Dispatch deferred scroll events for offsets the layout clamped, now
        // that the last resolve of the frame has run (#144).
        self.dispatch_scroll_clamp_events();
        // The `error` events of pictures that failed to load (#2202/#2203).
        self.dispatch_img_error_events();
    }

    /// Lay out again what bounds-signal subscribers wrote, in the frame that
    /// woke them (issue #1764), at most [`BOUNDS_SETTLE_PASSES`] times.
    ///
    /// A subscriber measures the layout that just finished and writes from
    /// it — a dropdown placed back inside the viewport, a spacer sized to a
    /// row (#529). Without this its write waited for the next frame, and the
    /// frame being painted showed the old geometry: a dropdown past the
    /// window's edge for one frame, a spacer at its estimate. Each pass
    /// publishes the bounds again, so a subscriber reading its own write's
    /// result settles here too; one that never settles is cut off by the cap
    /// and continues next frame, as it did before.
    fn settle_bounds_writes(&mut self, viewport_width: f32, viewport_height: f32) {
        for _ in 0..BOUNDS_SETTLE_PASSES {
            let Some(doc) = self.doc.clone() else { return };
            {
                let mut d = doc.borrow_mut();
                if d.tree.invalidation.dirty_nodes.is_empty()
                    && !d.tree.invalidation.styles_dirty
                    && !d.layout_pending()
                {
                    return;
                }
                let _ = d.take_dirty_nodes();
                d.resolve_layout(viewport_width, viewport_height);
            }
            self.after_layout(&doc, viewport_width, viewport_height);
            self.refresh_bounds_signals();
        }
        if let Some(doc) = &self.doc {
            let d = doc.borrow();
            if !d.tree.invalidation.dirty_nodes.is_empty()
                || d.tree.invalidation.styles_dirty
                || d.layout_pending()
            {
                tracing::debug!(
                    "bounds subscribers still writing after {BOUNDS_SETTLE_PASSES} settle \
                     passes; the rest is laid out next frame"
                );
            }
        }
    }

    /// Refresh element-bounds signals against the freshly-computed layout.
    ///
    /// Measures every registered node **while holding the document borrow**,
    /// then releases it before publishing. Subscribers (e.g. timeline-style
    /// widgets reading a strip's measured width) re-run synchronously inside
    /// `update_bounds_signals`, and a reactive `style:` closure — the idiom
    /// [`NodeHandle::bounds_signal`]'s own docs recommend — takes
    /// `doc.borrow_mut()` to patch the attribute. Publishing under the read
    /// borrow made that a `BorrowMutError` (#141).
    ///
    /// Called from `resolve_and_repaint` and from `resize_layout` — the resize
    /// path drains the dirty set, so the subsequent paint skips
    /// `resolve_and_repaint` and this is the only refresh a pure resize gets
    /// (#145).
    fn refresh_bounds_signals(&self) {
        let Some(doc) = &self.doc else { return };

        // Phase 1: measure under the read borrow.
        let (doc_key, measured) = {
            let d = doc.borrow();
            let doc_key = d.doc_key();
            let measured: std::collections::HashMap<u64, (f32, f32, f32, f32)> =
                rinch_core::reactive::registered_bounds_nodes(doc_key)
                    .into_iter()
                    .filter_map(|node_id| {
                        d.tree.nodes.get(node_id)?;
                        // The box the node is *painted* in — the same rect
                        // `ClickContext::element_x` carries, which is the
                        // promise `NodeHandle::bounds_signal`'s own docs make
                        // (#203).
                        Some((node_id, painted_element_box(&d.tree, node_id)))
                    })
                    .collect();
            (doc_key, measured)
        };

        // Phase 2: publish with no document borrow held, so a woken effect is
        // free to mutate the DOM.
        rinch_core::reactive::update_bounds_signals(doc_key, |node_id| {
            measured.get(&node_id).copied()
        });
    }

    /// Dispatch deferred scroll events for offsets the layout engine clamped.
    ///
    /// `resolve_layout` clamps a scroll container's offset when its content
    /// shrinks or its viewport grows (#144). The clamp runs while this app
    /// holds the document borrow, so the engine queues the (node, offset)
    /// pairs; this drains them once the borrow is released and fires the same
    /// `data-onscroll` handlers input-driven scrolling does.
    ///
    /// Every programmatic scroll that moved a box is queued the same way
    /// (`NodeTree::queue_scroll_event`): a `set_scroll_top`/`scroll_to`
    /// write, a scroll into view, a caret reveal. A browser fires `scroll`
    /// whatever moved the box, and a list that draws only the rows in view
    /// keeps its window on that event.
    ///
    /// Each event carries where the box is **now**, on both axes, as
    /// [`Self::scroll_event_for`] reads it for a gesture: a browser's
    /// handler reads `scrollTop` when it runs, and a write made after the one
    /// that queued the event (a later wheel step in the same frame) is what
    /// the handler must see. A handler that scrolls again queues its own
    /// event, which the next drain fires; this one does not loop.
    fn dispatch_scroll_clamp_events(&mut self) {
        let Some(doc) = self.doc.clone() else { return };
        let clamps = doc.borrow_mut().drain_scroll_clamps();
        if clamps.is_empty() {
            return;
        }
        // Resolve handler ids under a read borrow, then drop it before
        // dispatching — handlers are user code and may call back into the
        // document.
        let mut to_fire: Vec<(usize, rinch_core::events::ScrollEvent)> = Vec::new();
        {
            let d = doc.borrow();
            for (node, _) in clamps {
                if let Some(handler_id) = d
                    .tree
                    .nodes
                    .get(node.0)
                    .and_then(|n| n.attributes().get("data-onscroll"))
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    to_fire.push((handler_id, Self::scroll_event_for(&d.tree, node.0)));
                }
            }
        }
        for (handler_id, event) in to_fire {
            use rinch_core::events::{EventHandlerId, dispatch_scroll_event};
            dispatch_scroll_event(EventHandlerId(handler_id), event);
        }
    }

    /// Fire `onerror` (`data-onerror`) on each `<img>` whose picture failed
    /// to load since the last call: the browser's `error` event (#2202,
    /// #2203). The failure is learnt during layout (a load's answer is drained
    /// there, and a malformed `data:` URL fails as its `src` is written), so
    /// the handlers run here, after it, with no borrow of the document held:
    /// they are app code and usually write to the document (a fallback
    /// picture, initials in its place), which the bounds settle pass that
    /// follows lays out in this same frame.
    fn dispatch_img_error_events(&mut self) {
        let Some(doc) = self.doc.clone() else { return };
        let failed = doc.borrow_mut().drain_img_errors();
        if failed.is_empty() {
            return;
        }
        let to_fire: Vec<usize> = {
            let d = doc.borrow();
            failed
                .iter()
                .filter_map(|node| {
                    d.tree
                        .nodes
                        .get(node.0)
                        .and_then(|n| n.attributes().get("data-onerror"))
                        .and_then(|s| s.parse::<usize>().ok())
                })
                .collect()
        };
        let _dispatching = rinch_core::push_dispatching_doc(self.doc_key());
        for handler_id in to_fire {
            rinch_core::events::dispatch_event(rinch_core::events::EventHandlerId(handler_id));
        }
    }

    /// The [`ScrollEvent`](rinch_core::events::ScrollEvent) describing where a
    /// container currently sits.
    ///
    /// Read off the node *after* every axis of a gesture has been applied, so a
    /// diagonal wheel's single event carries both new offsets rather than one
    /// new and one stale (#177).
    pub(crate) fn scroll_event_for(
        tree: &rinch_dom::NodeTree,
        node_id: u64,
    ) -> rinch_core::events::ScrollEvent {
        let (left, top) = tree.get(node_id).map_or((0.0, 0.0), |n| n.scroll_offset);
        rinch_core::events::ScrollEvent::new(top, left)
    }

    /// Apply deferred scroll-into-view requests.
    ///
    /// Must be called AFTER `resolve_layout` so node positions are valid.
    /// Each request moves every scroller the target is in, innermost first and
    /// the page last, on both axes — the browser's `scrollIntoView` (#842; see
    /// `scroll_into_view.rs`).
    fn apply_scroll_into_view(&mut self) {
        let Some(doc) = &self.doc else { return };
        let (nearest, placed) = {
            let mut d = doc.borrow_mut();
            (
                d.drain_scroll_into_view_requests(),
                d.drain_scroll_to_fraction_requests(),
            )
        };
        if nearest.is_empty() && placed.is_empty() {
            return;
        }
        // The "nearest" requests first, then the placed ones
        // (`NodeHandle::scroll_to_fraction`): a placement asked for in the same
        // frame as a caret's scroll is where the view ends up.
        let requests = nearest
            .into_iter()
            .map(|n| (n, None))
            .chain(placed.into_iter().map(|(n, f, m)| (n, Some((f, m)))));

        for (target, placement) in requests {
            let mut d = doc.borrow_mut();
            if scroll_into_view::reveal(&mut d, target.0, placement) {
                self.scene_dirty = true;
            }
        }
    }

    /// Resize the document layout.
    pub fn resize_layout(&mut self, width: u32, height: u32) {
        let width = width.max(1);
        let height = height.max(1);
        let Some(doc) = self.doc.clone() else { return };
        // A layout too: a content-sized document's guard reads its cause
        // (#2552), as `resolve_and_repaint` does.
        self.note_content_sized_layout();
        {
            let mut d = doc.borrow_mut();
            d.resolve_layout(width as f32, height as f32);
            let _ = d.take_dirty_nodes();
        }
        self.scene_dirty = true;
        // Layout at the new size may have clamped scroll offsets — notify (#144).
        self.dispatch_scroll_clamp_events();
        // The drain above emptied the dirty set, so the subsequent paint skips
        // `resolve_and_repaint`; without this a pure resize leaves bounds
        // signals reporting the pre-resize geometry (#145).
        self.refresh_bounds_signals();
        self.settle_bounds_writes(width as f32, height as f32);
    }

    /// Build the Vello scene from the current document state.
    ///
    /// The scene is painted via the `Painter` trait and a reference to the
    /// underlying `vello::Scene` is returned for the GPU renderer.
    #[cfg(any(feature = "gpu-renderer", feature = "android-gpu", feature = "embed"))]
    pub fn build_scene(&mut self, scale: f64, size: (u32, u32)) -> &Scene {
        self.build_scene_with(scale, size, false);
        self.painter.scene()
    }

    /// [`Self::build_scene`], with `sliced` set by the embed overlay
    /// (`RinchOverlayRenderer::render`, #1866): every `GameViewport` is offered
    /// to the painter as a base layer with no game of its own, and the frame
    /// is painted for the split compositor. Returns the frame's slices when
    /// it painted, `None` when the scene was cached (of the same kind).
    #[cfg(any(feature = "gpu-renderer", feature = "android-gpu", feature = "embed"))]
    pub(crate) fn build_scene_with(
        &mut self,
        scale: f64,
        size: (u32, u32),
        sliced: bool,
    ) -> Option<Vec<rinch_dom::paint::slicing::SurfaceSlice>> {
        use rinch_dom::perf::{Counter, FullRepaintReason};
        #[cfg(software_shell)]
        self.note_gpu_frame();
        if !self.scene_dirty && self.scene_is_full && self.scene_sliced == sliced {
            self.perf_add(Counter::PaintCachedFrames, 1);
            return None;
        }

        let paint_start = Instant::now();
        let requested = sliced;
        let mut sliced = sliced;
        let slices = loop {
            self.painter.reset();
            if sliced {
                self.painter.begin_slicing(peniko::kurbo::Rect::new(
                    0.0,
                    0.0,
                    (size.0 as f64 * scale).round(),
                    (size.1 as f64 * scale).round(),
                ));
            }
            self.painter.set_tile_target(peniko::kurbo::Rect::new(
                0.0,
                0.0,
                (size.0 as f64 * scale).round(),
                (size.1 as f64 * scale).round(),
            ));
            rinch_dom::paint::set_bases_without_game(sliced);
            if let Some(doc) = &self.doc {
                let mut d = doc.borrow_mut();
                let d = &mut *d;
                // No dirty region here, but the lists still have to be consumed:
                // they only ever grew on a GPU build, and `prev_layout` must be
                // advanced by the paint that draws the new boxes
                // (`NodeTree::consume_paint_dirty`).
                d.tree.consume_paint_dirty();
                rinch_dom::paint::paint_document(
                    &d.tree,
                    &mut self.painter,
                    scale,
                    (size.0 as f32, size.1 as f32),
                    &mut d.font_cx,
                    &mut d.layout_cx,
                );
                // Drop the shaped lines of text paint stopped drawing
                // (`rinch_dom::text_residency`).
                d.settle_text_residency();
            }

            // Render drag-and-drop snapshot overlay (if not suppressed by drop target)
            if let Some(ref drag) = self.active_dnd {
                if rinch_core::events::is_drag_ghost_visible() {
                    use peniko::kurbo::Affine;
                    // Logical anchor/cursor, device-pixel snapshot — see
                    // `ActiveDrag::ghost_translate` (#299).
                    let (tx, ty) = drag.ghost_translate(scale);
                    self.painter
                        .append_scene(&drag.snapshot, Affine::translate((tx, ty)));
                }
            }

            // Paint inspect mode highlight overlay
            if let Some((x, y, w, h)) = self.inspect_highlight {
                Self::paint_inspect_overlay(&mut self.painter, scale, x, y, w, h);
            }
            // The `title` tooltip (#1646), over everything else.
            Self::paint_title_tooltip(self.title_tooltip.shown.as_ref(), &mut self.painter, scale);
            rinch_dom::paint::set_bases_without_game(false);
            let _ = rinch_dom::paint::take_base_refused();
            let slices = self.painter.take_slices();
            // Something over a viewport reads the backdrop it lands on
            // (grayscale's saturation layer, D5a): in an above slice that
            // backdrop holds no clear and none of what the viewport's corners
            // keep, so the frame is painted again with the viewports cleared in
            // the scene, as `scene()` does (approximate inside clips). The embed
            // overlay has no game to keep out of the scene, so it needs no
            // suspension as the desktop window's does: the next sliced paint
            // tries again (#1883 review).
            if sliced && slices.iter().any(|s| s.tainted) {
                sliced = false;
                continue;
            }
            break slices;
        };

        // This path has no dirty region: every painted frame re-encodes the
        // whole scene (the desktop window uses `build_gpu_frame`, #1718).
        if let Some(doc) = &self.doc {
            let d = doc.borrow();
            let perf = &d.tree.perf;
            let surface_px =
                ((size.0 as f64 * scale).round() * (size.1 as f64 * scale).round()) as u64;
            perf.bump(Counter::PaintFrames);
            perf.full_repaint(FullRepaintReason::Gpu);
            perf.add(Counter::RepaintedPx, surface_px);
            perf.add(Counter::SurfacePx, surface_px);
            perf.add(Counter::VelloClipTiles, self.painter.clip_tiles());
            self.painter.take_glyph_stats().add_to(perf);
            perf.add_elapsed(Counter::TimePaintNs, paint_start);
        }

        self.scene_dirty = false;
        self.scene_is_full = true;
        self.scene_sliced = requested;
        self.repaint_unattributed = false;
        // This frame consumed the dirty lists, so the software pixmap — if a
        // window ever presents with software again after presenting with the
        // GPU (a `show_window` re-creation can switch) — no longer has a
        // region that would bring it up to date. Its next frame is a full one.
        #[cfg(software_shell)]
        {
            self.has_previous_frame = false;
        }
        Some(slices)
    }

    /// Paint the frame's scene: the document (under `rects`, a partial
    /// frame's damage, when given), then the drag ghost, the inspect
    /// highlight and the `title` tooltip. With `slicing` (the window rect),
    /// GPU surfaces may be split out (#1865); their slices are returned.
    #[cfg(all(feature = "gpu-renderer", software_shell))]
    fn paint_frame_scene(
        &mut self,
        scale: f64,
        size: (u32, u32),
        rects: Option<&[peniko::kurbo::Rect]>,
        ghost_now: Option<peniko::kurbo::Rect>,
        slicing: Option<peniko::kurbo::Rect>,
    ) -> Vec<rinch_dom::paint::slicing::SurfaceSlice> {
        #[cfg(test)]
        {
            self.split.passes += 1;
        }
        self.painter.reset();
        if let Some(window) = slicing {
            self.painter.begin_slicing(window);
            self.painter.refuse_split(&self.split.capped);
        }
        // The target a partial frame is rendered to reaches the damage's far
        // corner (`build_gpu_frame_split`); `S4` can shrink it after this paint.
        let (w, h) = (
            (size.0 as f64 * scale).round(),
            (size.1 as f64 * scale).round(),
        );
        let far = |edge: fn(&peniko::kurbo::Rect) -> f64, whole: f64| {
            rects.map_or(whole, |rects| {
                rects.iter().map(edge).fold(0.0, f64::max).ceil().min(whole)
            })
        };
        self.painter.set_tile_target(peniko::kurbo::Rect::new(
            0.0,
            0.0,
            far(|r| r.x1, w),
            far(|r| r.y1, h),
        ));
        if let Some(rects) = rects {
            rinch_dom::paint::set_dirty_rects(Some(rects));
        }
        if let Some(doc) = &self.doc {
            let mut d = doc.borrow_mut();
            let d = &mut *d;
            rinch_dom::paint::paint_document(
                &d.tree,
                &mut self.painter,
                scale,
                (size.0 as f32, size.1 as f32),
                &mut d.font_cx,
                &mut d.layout_cx,
            );
            // Drop the shaped lines of text paint stopped drawing
            // (`rinch_dom::text_residency`).
            d.settle_text_residency();
        }
        rinch_dom::paint::set_dirty_region(None);
        if let (Some(drag), Some(_)) = (&self.active_dnd, ghost_now) {
            use peniko::kurbo::Affine;
            let (tx, ty) = drag.ghost_translate(scale);
            // Routed like any draw, so a ghost over a split surface is over it.
            self.painter
                .append_scene(&drag.snapshot, Affine::translate((tx, ty)));
        }
        if let Some((x, y, w_r, h_r)) = self.inspect_highlight {
            Self::paint_inspect_overlay(&mut self.painter, scale, x, y, w_r, h_r);
        }
        Self::paint_title_tooltip(self.title_tooltip.shown.as_ref(), &mut self.painter, scale);
        let slices = self.painter.take_slices();
        if slicing.is_some() {
            self.split.seen.note_pass(
                rects,
                &slices,
                self.painter.blocked_splits(),
                &self.split.capped,
            );
        }
        slices
    }

    /// How many frames were painted again for the split memory cap (D6).
    #[cfg(all(test, feature = "gpu-renderer", software_shell))]
    pub(crate) fn split_cap_repaints(&self) -> u32 {
        self.split.cap_repaints
    }

    /// Paint passes so far (#1865: a frame paints once, again for a taint,
    /// and again only as the safety net for a region its damage missed).
    #[cfg(all(test, feature = "gpu-renderer", software_shell))]
    pub(crate) fn split_paint_passes(&self) -> u32 {
        self.split.passes
    }

    /// Whether the last painted frame tainted (splitting suspended for the
    /// full count from it).
    #[cfg(all(test, feature = "gpu-renderer", software_shell))]
    pub(crate) fn split_tainted_this_frame(&self) -> bool {
        self.split.suspended == SPLIT_TAINT_FRAMES
    }

    /// Whether this frame may split GPU surfaces out of the scene (#1865):
    /// the runtime's call, made before each [`Self::build_gpu_frame`].
    #[cfg(all(feature = "gpu-renderer", software_shell))]
    pub fn set_split_enabled(&mut self, enabled: bool) {
        if enabled != self.split.enabled {
            self.split.enabled = enabled;
            if !enabled && !self.split.kept.is_empty() {
                // Repainted in full next frame, the surfaces in the scene.
                self.scene_dirty = true;
            }
        }
    }

    /// The desktop GPU renderer's frame (#1718): like [`Self::build_scene`],
    /// but limited to the frame's damage when the renderer's UI texture still
    /// holds the previous frame, as the software path is.
    ///
    /// `target` is `None` when the UI texture holds the frame this app last
    /// built, or why it does not (it was never rendered, it was resized, or
    /// it was rendered over another base colour), which makes the frame a
    /// full one. A partial frame encodes only the subtrees its damage reaches
    /// and is rendered into a target the size of the damage's bounds; the
    /// renderer copies each damage rect from it into the UI texture. A frame
    /// whose damage names nothing renders nothing.
    #[cfg(all(feature = "gpu-renderer", software_shell))]
    pub fn build_gpu_frame(
        &mut self,
        scale: f64,
        size: (u32, u32),
        target: Option<rinch_dom::perf::FullRepaintReason>,
    ) -> GpuFrame<'_> {
        self.build_gpu_frame_split(scale, size, target).0
    }

    /// [`Self::build_gpu_frame`], and the change it made to the split
    /// surfaces (#1865) for the renderer to apply before presenting it.
    #[cfg(all(feature = "gpu-renderer", software_shell))]
    pub fn build_gpu_frame_split(
        &mut self,
        scale: f64,
        size: (u32, u32),
        target: Option<rinch_dom::perf::FullRepaintReason>,
    ) -> (GpuFrame<'_>, Option<crate::shell::split_frame::SplitChange>) {
        let kind = self.gpu_frame_kind(scale, size, target);
        let change = self.split.change.take();
        self.split.last_kind = Some(kind.clone());
        let scene = self.painter.scene();
        let frame = match kind {
            GpuFrameKind::Unchanged => GpuFrame::Unchanged,
            GpuFrameKind::Full => GpuFrame::Full(scene),
            GpuFrameKind::Partial { size, rects } => GpuFrame::Partial { scene, size, rects },
        };
        (frame, change)
    }

    /// The frame the last [`Self::build_gpu_frame_split`] built, again: the
    /// runtime builds a frame twice when a `GameViewport` base split is
    /// refused (#1866), and presents the second.
    #[cfg(all(feature = "gpu-renderer", software_shell))]
    pub fn last_gpu_frame(&mut self) -> GpuFrame<'_> {
        let scene = self.painter.scene();
        match self.split.last_kind.take() {
            Some(GpuFrameKind::Full) => GpuFrame::Full(scene),
            Some(GpuFrameKind::Partial { size, rects }) => GpuFrame::Partial { scene, size, rects },
            Some(GpuFrameKind::Unchanged) | None => GpuFrame::Unchanged,
        }
    }

    /// The work of [`Self::build_gpu_frame`], the frame named, not borrowed.
    #[cfg(all(feature = "gpu-renderer", software_shell))]
    fn gpu_frame_kind(
        &mut self,
        scale: f64,
        size: (u32, u32),
        target: Option<rinch_dom::perf::FullRepaintReason>,
    ) -> GpuFrameKind {
        use rinch_dom::perf::Counter;
        self.note_gpu_frame();
        if !self.scene_dirty && target.is_none() {
            self.perf_add(Counter::PaintCachedFrames, 1);
            return GpuFrameKind::Unchanged;
        }
        let w = (size.0 as f64 * scale).round() as u32;
        let h = (size.1 as f64 * scale).round() as u32;
        let paint_start = Instant::now();
        // Attributed (S4) only while something is kept split: a change
        // inside a kept region painted after its surface re-renders the
        // region's above slices and not below there.
        let attribute = self.split.enabled && !self.split.kept.is_empty();
        // A cached scene the renderer no longer holds is painted again, in
        // full, but with nothing in the document changed there is no damage
        // to work out: its paint-dirty lists are empty.
        let FrameDamage {
            mut full,
            mut damage,
            ghost_now,
            inspect_now,
            tooltip_now,
            by_node,
        } = self.frame_damage(scale, w, h, target, true, attribute);
        // The lists are consumed: the software pixmap (should this window
        // present with it again) no longer has a region to catch up with.
        self.has_previous_frame = false;

        // Split surfaces (#1865). A frame whose damage meets a kept surface's
        // region repaints all of the region: every node over it is painted
        // again, the surface split again, and its slices replaced whole. A
        // window that stops splitting repaints in full, its surfaces back in
        // the scene.
        let split_window = peniko::kurbo::Rect::new(0.0, 0.0, w as f64, h as f64);
        if !self.split.enabled && !self.split.kept.is_empty() && full.is_none() {
            full = Some(rinch_dom::perf::FullRepaintReason::Invalidated);
        }
        // The frame's own damage, before any region is added to it: what
        // tells a moved blocker from a change painted over it (#2511).
        let own_damage: Vec<peniko::kurbo::Rect> = damage.rects().to_vec();
        // Damage meeting a kept region has the region added, to a fixpoint:
        // a region added can merge the damage into a rect that meets another
        // (#1899 review, case 3).
        let mut split_hit: Vec<usize> = Vec::new();
        let meets = |d: &rinch_dom::paint::DamageRegion, r: &peniko::kurbo::Rect| {
            d.rects()
                .iter()
                .any(|d| d.x0 < r.x1 && r.x0 < d.x1 && d.y0 < r.y1 && r.y0 < d.y1)
        };
        // The damage's rects are disjoint: R is covered when what they hold
        // of it is all of it.
        let covers = |d: &rinch_dom::paint::DamageRegion, r: &peniko::kurbo::Rect| {
            split_seen::covers(d.rects(), r)
        };
        // A kept region is added whole when the damage meets it or the
        // surface element's ink (its shadow, border, padding): the frame
        // paints the surface there and splits it again, and a slice needs
        // all of R painted. Without the ink, damage on a shadow alone was
        // caught only after the paint, and the frame painted twice (#1899
        // review: a caret blinking in a surface's shadow, every blink).
        let grow =
            |damage: &mut rinch_dom::paint::DamageRegion,
             full: &mut Option<rinch_dom::perf::FullRepaintReason>,
             hit: &mut Vec<usize>,
             kept: &[(usize, peniko::kurbo::Rect)],
             ink: &std::collections::HashMap<usize, peniko::kurbo::Rect>| {
                let mut changed = true;
                while changed && full.is_none() {
                    changed = false;
                    for (id, r) in kept {
                        if !hit.contains(id)
                            && (meets(damage, r) || ink.get(id).is_some_and(|k| meets(damage, k)))
                        {
                            hit.push(*id);
                            changed = true;
                            if damage.add(*r) {
                                *full = Some(rinch_dom::perf::FullRepaintReason::RegionTooLarge);
                            }
                        }
                    }
                }
            };
        if self.split.enabled && full.is_none() && !damage.is_empty() {
            grow(
                &mut damage,
                &mut full,
                &mut split_hit,
                &self.split.kept,
                &self.split.ink,
            );
        }
        // S4: the changes meeting a kept region are placed in paint order
        // against its surface's split: paint reports when it starts each node
        // that paints one (`set_paint_order_watch`).
        let rect_meets = |a: &peniko::kurbo::Rect, b: &peniko::kurbo::Rect| {
            a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1
        };
        let by_node = by_node.filter(|_| full.is_none() && !split_hit.is_empty());
        let watch: Vec<u64> = by_node
            .iter()
            .flatten()
            .filter(|d| {
                d.rects
                    .iter()
                    .any(|r| self.split.kept.iter().any(|(_, k)| rect_meets(r, k)))
            })
            .filter_map(|d| d.node)
            .collect();
        if !watch.is_empty()
            && let Some(doc) = &self.doc
        {
            rinch_dom::paint::set_paint_order_watch(&doc.borrow().tree, &watch, true);
        }
        // Opened only for a frame with a GPU frame to split: with none, the
        // painter keeps no mirror of the open clips at all.
        let slicing = (self.split.enabled
            && self.split.suspended == 0
            && rinch_dom::paint::has_surface_gpu_images())
        .then_some(split_window);
        self.split.suspended = self.split.suspended.saturating_sub(1);
        // The memory cap's refusals (D6) are retried when the cap grows, or
        // after a while. A resize that does not grow it keeps them (#1911
        // review: a resize storm otherwise painted every frame twice).
        self.split.capped_frames = self.split.capped_frames.saturating_sub(1);
        if crate::shell::split_frame::cap_grew(self.split.capped_at, (w, h))
            || self.split.capped_frames == 0
        {
            self.split.capped.clear();
        }
        self.split.capped_at = (w, h);
        let cap = crate::shell::split_frame::split_memory_cap((w, h));
        // A surface this frame may split that it does not keep (splitting
        // back on, a suspension run out, its blocker repainted, a cap retry)
        // has its region added as a kept one's is, from where a sliced paint
        // last found it (#2511); a blocked one only when its blocker may have
        // moved (`SeenSurfaces::may_split`). Without it the slice came out short and the
        // frame was painted again with the region added: this paints that
        // once. After the kept regions' growth and the S4 watch, which are
        // what they were, so a frame paints what its second paint did.
        if slicing.is_some() && full.is_none() && !damage.is_empty() {
            loop {
                let mut changed = false;
                let offered =
                    self.split
                        .seen
                        .may_split(&self.split.kept, &self.split.capped, &own_damage);
                for s in &offered {
                    if !split_hit.contains(&s.id)
                        && (meets(&damage, &s.region) || meets(&damage, &s.ink))
                    {
                        split_hit.push(s.id);
                        changed = true;
                        if damage.add(s.region) {
                            full = Some(rinch_dom::perf::FullRepaintReason::RegionTooLarge);
                        }
                    }
                }
                if !changed || full.is_some() {
                    break;
                }
                grow(
                    &mut damage,
                    &mut full,
                    &mut split_hit,
                    &self.split.kept,
                    &self.split.ink,
                );
            }
        }

        let mut partial = full.is_none() && !damage.is_empty();
        // The kept regions below is not re-rendered over this frame (S4).
        let mut below_kept: Vec<(u32, u32, u32, u32)> = Vec::new();
        if full.is_some() || partial {
            let mut slices;
            loop {
                let rects = partial.then(|| damage.rects().to_vec());
                slices = loop {
                    let slices =
                        self.paint_frame_scene(scale, size, rects.as_deref(), ghost_now, slicing);
                    if slices.iter().any(|s| s.tainted) {
                        // Something over a surface reads its backdrop (D5a):
                        // this frame is painted again with every surface in
                        // the scene.
                        self.split.suspended = SPLIT_TAINT_FRAMES;
                        break self.paint_frame_scene(
                            scale,
                            size,
                            rects.as_deref(),
                            ghost_now,
                            None,
                        );
                    }
                    // The memory cap (D6): what stays split from earlier
                    // frames, then this frame's slices in paint order until
                    // one does not fit. It and the rest are painted again in
                    // the scene, and stay there until the cap is retried.
                    let new: Vec<_> = slices
                        .iter()
                        .map(crate::shell::split_frame::SliceCost::of)
                        .collect();
                    let kept: Vec<_> = if full.is_some() {
                        Vec::new()
                    } else {
                        self.split
                            .costs
                            .iter()
                            .filter(|c| {
                                !split_hit.contains(&c.surface_id)
                                    && !new.iter().any(|n| n.surface_id == c.surface_id)
                            })
                            .copied()
                            .collect()
                    };
                    let over = crate::shell::split_frame::over_cap(&kept, &new, cap);
                    if over.is_empty() {
                        break slices;
                    }
                    if over.iter().all(|id| self.split.capped.contains(id)) {
                        // The painter split what it was told to refuse: a
                        // painter bug. Every surface goes to the scene rather
                        // than paint forever, and splitting is suspended as
                        // for taint, so a broken painter does not pay a
                        // second paint every frame in silence.
                        debug_assert!(
                            false,
                            "the painter split a surface refused for the cap: {over:?}"
                        );
                        if !self.split.cap_guard_logged {
                            self.split.cap_guard_logged = true;
                            tracing::error!(
                                "rinch: the painter split render surfaces {over:?} refused for the \
                                 split memory cap; splitting suspended (#1865 D6)"
                            );
                        }
                        self.split.suspended = SPLIT_TAINT_FRAMES;
                        break self.paint_frame_scene(
                            scale,
                            size,
                            rects.as_deref(),
                            ghost_now,
                            None,
                        );
                    }
                    #[cfg(debug_assertions)]
                    for id in &over {
                        tracing::debug!(
                            "rinch: render surface {id} drawn in-scene: split memory cap \
                             ({cap} bytes, #1865 D6)"
                        );
                    }
                    if self.split.capped.is_empty() {
                        self.split.capped_frames = SPLIT_CAP_RETRY_FRAMES;
                    }
                    self.split.capped.extend(over);
                    #[cfg(test)]
                    {
                        self.split.cap_repaints += 1;
                    }
                };
                // A slice is whole only if the frame painted all of its region:
                // a partial frame culls what is over R outside its damage
                // (the surface itself is painted, and split, by its ink rect:
                // padding, border, shadow; #1899 review). A split whose R the
                // damage does not cover has its R added, and the frame is
                // painted again.
                if !partial {
                    break;
                }
                let short: Vec<(usize, peniko::kurbo::Rect)> = slices
                    .iter()
                    .filter_map(|s| {
                        let (x, y, sw, sh) = s.region;
                        let r = peniko::kurbo::Rect::new(
                            x as f64,
                            y as f64,
                            (x + sw) as f64,
                            (y + sh) as f64,
                        );
                        (sw > 0 && sh > 0 && !covers(&damage, &r)).then_some((s.surface_id, r))
                    })
                    .collect();
                if short.is_empty() {
                    break;
                }
                for (id, r) in &short {
                    if !split_hit.contains(id) {
                        split_hit.push(*id);
                    }
                    if damage.add(*r) {
                        full = Some(rinch_dom::perf::FullRepaintReason::RegionTooLarge);
                    }
                }
                grow(
                    &mut damage,
                    &mut full,
                    &mut split_hit,
                    &self.split.kept,
                    &self.split.ink,
                );
                partial = full.is_none();
            }
            if !watch.is_empty()
                && let Some(doc) = &self.doc
            {
                rinch_dom::paint::set_paint_order_watch(&doc.borrow().tree, &watch, false);
            }
            // S4: a kept surface split again at the same region, where every
            // change that meets the region was painted after its split, left
            // below unchanged there: it went to the region's above slices,
            // and below is cut out around the region. Below is not
            // re-rendered over it. A change placed by no node's paint (a
            // removed node, a moved or reordered subtree) is not after it.
            if partial && let Some(by_node) = &by_node {
                let starts = self.painter.node_starts();
                for (i, sl) in slices.iter().enumerate() {
                    let (x, y, sw, sh) = sl.region;
                    let r = peniko::kurbo::Rect::new(
                        x as f64,
                        y as f64,
                        (x + sw) as f64,
                        (y + sh) as f64,
                    );
                    // A surface whose region moved was moved by its own node
                    // or an ancestor, painted before its split: that change
                    // is not above-only, so no check of the region is
                    // needed here (#1923 review: the check was unreachable).
                    if !split_hit.contains(&sl.surface_id) || sw == 0 || sh == 0 {
                        continue;
                    }
                    let above_only = by_node.iter().all(|d| {
                        !d.rects.iter().any(|q| rect_meets(q, &r))
                            || d.node
                                .and_then(|n| starts.get(&n))
                                .is_some_and(|&first| first > i)
                    });
                    if above_only {
                        below_kept.push(sl.region);
                    }
                }
            }
            if self.split.enabled || !self.split.kept.is_empty() {
                let all = full.is_some();
                let before: Vec<usize> = self.split.kept.iter().map(|(id, _)| *id).collect();
                if all {
                    self.split.kept.clear();
                    self.split.costs.clear();
                    self.split.ink.clear();
                } else {
                    self.split.kept.retain(|(id, _)| !split_hit.contains(id));
                    self.split
                        .costs
                        .retain(|c| !split_hit.contains(&c.surface_id));
                }
                for s in &slices {
                    let (x, y, sw, sh) = s.region;
                    self.split.ink.insert(s.surface_id, s.ink);
                    self.split.kept.retain(|(id, _)| *id != s.surface_id);
                    self.split.costs.retain(|c| c.surface_id != s.surface_id);
                    self.split
                        .costs
                        .push(crate::shell::split_frame::SliceCost::of(s));
                    self.split.kept.push((
                        s.surface_id,
                        peniko::kurbo::Rect::new(
                            x as f64,
                            y as f64,
                            (x + sw) as f64,
                            (y + sh) as f64,
                        ),
                    ));
                }
                // A split surface gone frees memory: the refused are tried
                // again (D6). Not one the cap itself just sent to the scene,
                // which would retry, and refuse, on every frame.
                if before.iter().any(|id| {
                    !self.split.kept.iter().any(|(k, _)| k == id) && !self.split.capped.contains(id)
                }) {
                    self.split.capped.clear();
                }
                self.split.change = Some(crate::shell::split_frame::SplitChange {
                    drop: split_hit,
                    all,
                    add: slices,
                });
            }
        }
        self.last_ghost_rect = ghost_now;
        self.last_inspect_rect = inspect_now;
        self.title_tooltip.last_rect = tooltip_now;

        if let Some(doc) = &self.doc {
            let d = doc.borrow();
            let perf = &d.tree.perf;
            let surface_px = w as u64 * h as u64;
            match full {
                Some(reason) => {
                    perf.bump(Counter::PaintFrames);
                    perf.add(Counter::SurfacePx, surface_px);
                    perf.full_repaint(reason);
                    perf.add(Counter::RepaintedPx, surface_px);
                }
                None if damage.is_empty() => perf.bump(Counter::RepaintNone),
                None => {
                    perf.bump(Counter::PaintFrames);
                    perf.add(Counter::SurfacePx, surface_px);
                    perf.bump(Counter::RepaintPartial);
                    perf.add(Counter::DamageRects, damage.rects().len() as u64);
                    perf.add(Counter::RepaintedPx, (damage.area() as u64).min(surface_px));
                }
            }
            // The last pass over the scene, the one that is rendered; none
            // when nothing was painted, and the painter still holds an old one.
            if full.is_some() || partial {
                perf.add(Counter::VelloClipTiles, self.painter.clip_tiles());
            }
            // What this frame's glyph draws did (#2286): the atlas's hits,
            // misses, uploads and evictions, and the outlines.
            self.painter.take_glyph_stats().add_to(perf);
            perf.add_elapsed(Counter::TimePaintNs, paint_start);
        }
        self.scene_dirty = false;
        self.scene_is_full = full.is_some();

        if full.is_some() {
            return GpuFrameKind::Full;
        }
        let Some(bounds) = damage.bounds().filter(|_| partial) else {
            return GpuFrameKind::Unchanged;
        };
        // Whole device pixels: the damage is (`compute_damage` rounds out),
        // but a rect is never trusted to be.
        let px = |r: peniko::kurbo::Rect| {
            let x0 = (r.x0.floor().max(0.0) as u32).min(w);
            let y0 = (r.y0.floor().max(0.0) as u32).min(h);
            let x1 = (r.x1.ceil().max(0.0) as u32).min(w);
            let y1 = (r.y1.ceil().max(0.0) as u32).min(h);
            (x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0))
        };
        // The target reaches from the surface's origin to the damage's far
        // corner, and the scene is rendered there untranslated: Vello's
        // output for a pixel depends on where the target puts it (a scene
        // translated by 31px drew a glyph edge 7 levels off), so a partial
        // frame drawn anywhere else would not be the full frame's pixels.
        let (mut bx, mut by, mut bw, mut bh) = px(bounds);
        let mut rects: Vec<_> = damage
            .rects()
            .iter()
            .map(|r| px(*r))
            .filter(|r| r.2 > 0 && r.3 > 0)
            .collect();
        if !below_kept.is_empty() {
            // S4: what below keeps is not rendered or copied; the target
            // shrinks to what is left.
            for k in &below_kept {
                rects = rects.iter().flat_map(|r| subtract_px(*r, *k)).collect();
            }
            self.perf_add(Counter::SplitBelowKept, below_kept.len() as u64);
            let x1 = rects.iter().map(|r| r.0 + r.2).max().unwrap_or(0);
            let y1 = rects.iter().map(|r| r.1 + r.3).max().unwrap_or(0);
            bx = rects.iter().map(|r| r.0).min().unwrap_or(0);
            by = rects.iter().map(|r| r.1).min().unwrap_or(0);
            bw = x1.saturating_sub(bx);
            bh = y1.saturating_sub(by);
        }
        if rects.is_empty() || bw == 0 || bh == 0 {
            return GpuFrameKind::Unchanged;
        }
        GpuFrameKind::Partial {
            size: (bx + bw, by + bh),
            rects,
        }
    }

    /// The pixels a software debug screenshot captures: the frame last
    /// presented, read back **without repainting** (issue #364).
    ///
    /// The shell paints (`paint_software`) immediately before it captures,
    /// and that paint installs the frame maps — `SURFACE_PIXELS` for each
    /// `RenderSurface`, `VIEWPORT_PIXELS` for each inline video — and blits
    /// the compositor frames over the result. A second `build_pixels` here has
    /// none of that: when anything had dirtied the scene again in between, it
    /// repainted every surface and video as an empty box, into the very buffer
    /// the next frame presents from, so the PNG *and* the screen lost them.
    /// Reading the buffer back instead captures exactly what is on screen and
    /// leaves any new damage (`scene_dirty`) for the next real frame, which
    /// paints it with its frame maps. It is also what the GPU path has always
    /// done (`WgpuRenderer::capture_screenshot` reads the last rendered
    /// texture back).
    ///
    /// The buffer's own size is returned, which is the size last presented.
    /// Only before the first frame — no buffer yet — does this paint, at
    /// `scale` and `size`, with no frame maps: nothing has been presented,
    /// so no surface has been shown either.
    #[cfg(software_shell)]
    pub fn screenshot_pixels(&mut self, scale: f64, size: (u32, u32)) -> (&[u8], u32, u32) {
        if self.skia_painter.is_none() {
            return self.build_pixels(scale, size, false);
        }
        let painter = self.skia_painter.as_ref().unwrap();
        (painter.pixels(), painter.width(), painter.height())
    }

    /// Which pixels the software painter holds (#2698): a number that every
    /// [`Self::build_pixels`] changing a pixel moves on, and no other does.
    #[cfg(software_shell)]
    // Only the desktop runtime's present (and its tests) ask it; the Android
    // build has the software shell without that runtime.
    #[cfg_attr(not(feature = "windowing"), allow(dead_code))]
    pub(crate) fn pixels_generation(&self) -> u64 {
        self.pixels_generation
    }

    /// Build pixels via TinySkiaPainter for software rendering.
    ///
    /// Surface pixels are painted inline during paint traversal (like `<img>`),
    /// set via `rinch_dom::paint::set_surface_pixels()` before calling this.
    ///
    /// Uses dirty region caching: when only a few nodes changed, clears and
    /// repaints only the affected rectangular area, preserving unchanged pixels.
    ///
    /// Returns (pixels, width, height) in RGBA8 format. The painter is lazily
    /// created on first call and resized as needed.
    ///
    /// The buffer is the size of the window's surface, the size
    /// [`window_physical_size`](crate::window::window_physical_size) answers,
    /// whenever the shell gave one and `size` is its logical size (#2786; see
    /// `software_buffer_size`). The document is still laid out and painted at
    /// `size`. When the surface is wider or taller than `size` times `scale`
    /// (a 1000-pixel surface at 1.75 is laid out 571 wide, which is 999.25
    /// device pixels), the device pixels past the document show its edge (see
    /// `cover_surface_edges`).
    #[cfg(software_shell)]
    pub fn build_pixels(
        &mut self,
        scale: f64,
        size: (u32, u32),
        transparent: bool,
    ) -> (&[u8], u32, u32) {
        let (w, h) = self.software_buffer_size(scale, size);
        self.presents_gpu_frames = false;
        // A drag that started while the GPU presented owes its ghost (#3065).
        if let (Some(drag), Some(doc)) = (&mut self.active_dnd, &self.doc) {
            self.scene_dirty |= drag.snapshot_software.paint_owed(doc);
        }

        // Lazily create or resize the painter
        let first_frame = self.skia_painter.is_none();
        let resized = match &mut self.skia_painter {
            None => {
                self.skia_painter = Some(TinySkiaPainter::new(w, h));
                self.has_previous_frame = false;
                true
            }
            Some(painter) => {
                let r = painter.width() != w || painter.height() != h;
                if r {
                    painter.resize(w, h);
                    self.has_previous_frame = false;
                }
                r
            }
        };
        if resized {
            self.pixels_generation += 1;
        }
        if !self.scene_dirty {
            self.perf_add(rinch_dom::perf::Counter::PaintCachedFrames, 1);
        }

        if self.scene_dirty {
            let paint_start = Instant::now();

            // Surface and viewport nodes are marked paint-dirty by the shell,
            // at collect time — `mark_surface_nodes_paint_dirty` /
            // `mark_viewport_nodes_paint_dirty`. It cannot be done here: the
            // frame collectors clear `needs_redraw` before this runs, so a
            // `is_surface_dirty_by_id` scan from inside `build_pixels` answers
            // "no" for every surface that just delivered a frame — and worse,
            // on a path that called `build_pixels` with no frame map set at
            // all, marking the node would only guarantee it repaints
            // *without* its pixels. (The debug screenshot was such a path
            // until #364; it now reads the presented buffer back instead —
            // see `screenshot_pixels`.)

            use rinch_dom::perf::{Counter, FullRepaintReason};

            let fresh = if first_frame {
                Some(FullRepaintReason::FirstFrame)
            } else if resized {
                Some(FullRepaintReason::Resize)
            } else {
                None
            };
            let has_previous = self.has_previous_frame;
            let FrameDamage {
                full: full_reason,
                damage,
                ghost_now,
                inspect_now,
                tooltip_now,
                ..
            } = self.frame_damage(scale, w, h, fresh, has_previous, false);
            let painter = self.skia_painter.as_mut().unwrap();

            if full_reason.is_some() {
                painter.reset();
                if transparent {
                    painter.fill_transparent();
                } else {
                    painter.fill_white();
                }
                if let Some(doc) = &self.doc {
                    let mut d = doc.borrow_mut();
                    let d = &mut *d;
                    rinch_dom::paint::paint_document(
                        &d.tree,
                        painter,
                        scale,
                        (size.0 as f32, size.1 as f32),
                        &mut d.font_cx,
                        &mut d.layout_cx,
                    );
                }
            } else if !damage.is_empty() {
                // Clear and repaint only the damaged rects. Each is cleared on
                // its own; the paint prunes every subtree that touches none of
                // them, and draws through one clip: their union.
                for r in damage.rects() {
                    let (rx, ry) = (r.x0 as u32, r.y0 as u32);
                    let (rw, rh) = (r.width() as u32, r.height() as u32);
                    if transparent {
                        painter.clear_rect_transparent(rx, ry, rw, rh);
                    } else {
                        painter.clear_rect_white(rx, ry, rw, rh);
                    }
                }
                rinch_dom::paint::set_dirty_rects(Some(damage.rects()));
                // Not a plain `push_clip`: a box inside the damage has to be
                // drawn the way the full repaint draws it (#1007).
                painter.push_damage_clip(&damage);
                if let Some(doc) = &self.doc {
                    let mut d = doc.borrow_mut();
                    let d = &mut *d;
                    rinch_dom::paint::paint_document(
                        &d.tree,
                        painter,
                        scale,
                        (size.0 as f32, size.1 as f32),
                        &mut d.font_cx,
                        &mut d.layout_cx,
                    );
                }
                painter.pop_layer();
                rinch_dom::paint::set_dirty_region(None);
            }
            // Otherwise nothing on screen changed: every change this frame was
            // attributed, and none reached a visible pixel. The pixels on
            // screen are this frame's pixels. No overlay is up either — an
            // overlay always damages its own rect.

            // Drop the shaped lines of text this paint and the ones before it
            // stopped drawing (`rinch_dom::text_residency`).
            if full_reason.is_some() || !damage.is_empty() {
                if let Some(doc) = &self.doc {
                    doc.borrow_mut().settle_text_residency();
                }
            }

            // The device pixels past the document's edge (#2786), before the
            // overlays, which draw over them like any other pixel.
            if full_reason.is_some() || !damage.is_empty() {
                Self::cover_surface_edges(
                    painter.pixels_mut(),
                    (w, h),
                    Self::document_cover(scale, size),
                );
            }

            // Paint drag-and-drop snapshot overlay (if not suppressed by drop target)
            let ghost = self.active_dnd.as_ref().and_then(|drag| {
                let pixmap = drag.snapshot_software.painted()?;
                ghost_now.map(|_| (drag.ghost_translate(scale), pixmap))
            });
            if let Some(((tx, ty), pixmap)) = ghost {
                // Logical → device pixels, like the Vello twin above (#299):
                // the blit lands in a physical-pixel pixmap.
                Self::blit_drag_overlay(
                    painter.pixels_mut(),
                    w,
                    h,
                    &pixmap.pixels,
                    pixmap.width,
                    pixmap.height,
                    tx as i32 + pixmap.origin.0,
                    ty as i32 + pixmap.origin.1,
                );
            }
            // Carried into the next frame's damage so those pixels get
            // cleared when the ghost moves on or disappears (#173).
            self.last_ghost_rect = ghost_now;

            // Paint inspect mode highlight overlay (after all document painting)
            if let Some((x, y, w_r, h_r)) = self.inspect_highlight {
                Self::paint_inspect_overlay(painter, scale, x, y, w_r, h_r);
            }
            self.last_inspect_rect = inspect_now;

            // The `title` tooltip, over everything else (#1646).
            Self::paint_title_tooltip(self.title_tooltip.shown.as_ref(), painter, scale);
            self.title_tooltip.last_rect = tooltip_now;

            // Close the painter's frame (#885's pool trim) only when something
            // was painted: a frame whose damage named nothing touched no mask
            // or layer, and counting it would let an idle stream of such frames
            // shrink the trim window's view of real frames.
            let painted = full_reason.is_some() || !damage.is_empty();
            if painted {
                painter.end_frame();
            }
            // An overlay is drawn over the kept pixels even when no damage
            // was named, so it changes them too.
            if painted
                || ghost_now.is_some()
                || self.inspect_highlight.is_some()
                || self.title_tooltip.shown.is_some()
            {
                self.pixels_generation += 1;
            }
            let painter_stats = painter.take_stats();

            // Record what this frame cost and, for a full repaint, why.
            if let Some(doc) = &self.doc {
                let d = doc.borrow();
                let perf = &d.tree.perf;
                painter_stats.add_to(perf);
                let surface_px = w as u64 * h as u64;
                match full_reason {
                    Some(reason) => {
                        perf.bump(Counter::PaintFrames);
                        perf.add(Counter::SurfacePx, surface_px);
                        perf.full_repaint(reason);
                        perf.add(Counter::RepaintedPx, surface_px);
                    }
                    None if damage.is_empty() => perf.bump(Counter::RepaintNone),
                    None => {
                        perf.bump(Counter::PaintFrames);
                        perf.add(Counter::SurfacePx, surface_px);
                        perf.bump(Counter::RepaintPartial);
                        perf.add(Counter::DamageRects, damage.rects().len() as u64);
                        perf.add(Counter::RepaintedPx, (damage.area() as u64).min(surface_px));
                    }
                }
                perf.add_elapsed(Counter::TimePaintNs, paint_start);
            }

            self.scene_dirty = false;
            self.has_previous_frame = true;
        }

        (self.skia_painter.as_ref().unwrap().pixels(), w, h)
    }

    /// The size of the software buffer a paint at `scale` and the logical
    /// `size` draws into (#2786): the window's surface's
    /// ([`Self::set_surface_size`]) when `size` is that surface's logical
    /// size, as every shell takes it; else (no surface, or a caller painting
    /// at another size: a window prepared hidden, a test) `size` times
    /// `scale`, rounded. Not that product alone: at a fractional scale it
    /// can be a pixel off the surface (571 × 1.75 rounds to 999 for a
    /// 1000-pixel surface), which left the surface's last column unpainted
    /// or the buffer stretched by the compositor. The GPU renderer is
    /// configured at the surface's size too.
    #[cfg(software_shell)]
    fn software_buffer_size(&self, scale: f64, size: (u32, u32)) -> (u32, u32) {
        match self.surface_size {
            Some(surface) if rinch_platform::to_logical(surface, scale) == size => surface,
            _ => (
                (size.0 as f64 * scale).round() as u32,
                (size.1 as f64 * scale).round() as u32,
            ),
        }
    }

    /// How many device columns and rows a document laid out at the logical
    /// `size` covers whole at `scale`: `size` times `scale`, rounded down.
    /// The tolerance keeps a product that should be whole (1100 at 1.1) from
    /// losing a column to the float.
    #[cfg(software_shell)]
    fn document_cover(scale: f64, size: (u32, u32)) -> (u32, u32) {
        let whole = |logical: u32| (f64::from(logical) * scale + 1e-6).floor() as u32;
        (whole(size.0), whole(size.1))
    }

    /// Give the device columns and rows of a `buffer`-sized RGBA8 frame past
    /// `cover` (the ones the document covers whole, [`Self::document_cover`])
    /// the colour of the last column and row it does cover (#2786). A
    /// document laid out `L` logical pixels wide covers `L` × scale device
    /// pixels. `L` is the surface's width over the scale, rounded, so that
    /// can fall short of the surface by up to half the scale in device
    /// pixels, at any scale: 0.75 of a pixel at 1.75 (571 × 1.75 = 999.25 of
    /// 1000), 0.25 at 0.75 (1333 × 0.75 = 999.75), and a whole column at 3
    /// (333 × 3 = 999). Those pixels would otherwise show the frame's base,
    /// white or transparent, or a blend of it with the document's edge. A
    /// browser's viewport is the surface over the scale, unrounded, so its
    /// root background, and any box that reaches the viewport's edge, covers
    /// them; copying the last whole column and row out to the surface's edge
    /// is that, to within the gap.
    #[cfg(software_shell)]
    fn cover_surface_edges(pixels: &mut [u8], buffer: (u32, u32), cover: (u32, u32)) {
        let (w, h) = (buffer.0 as usize, buffer.1 as usize);
        let stride = w * 4;
        if pixels.len() < stride * h {
            return;
        }
        let (cw, ch) = (cover.0 as usize, cover.1 as usize);
        if cw > 0 && cw < w {
            for row in pixels.chunks_exact_mut(stride).take(h) {
                let (inside, past) = row.split_at_mut(cw * 4);
                let edge: [u8; 4] = inside[(cw - 1) * 4..].try_into().unwrap();
                past.as_chunks_mut::<4>().0.fill(edge);
            }
        }
        if ch > 0 && ch < h {
            let (inside, past) = pixels[..stride * h].split_at_mut(ch * stride);
            let edge = &inside[(ch - 1) * stride..];
            for row in past.chunks_exact_mut(stride) {
                row.copy_from_slice(edge);
            }
        }
    }

    /// What this frame repaints, decided once for both renderers: the
    /// reason it repaints in full (`fresh` — a first frame or a resize the
    /// caller saw — wins, then an invalidation recorded before the paint,
    /// then a target holding no previous frame, then a whole-document
    /// restyle), or else the damage the document and the overlays name.
    /// Consumes the paint-dirty lists, so their nodes' pixels are recorded
    /// where this frame draws them.
    #[cfg(software_shell)]
    fn frame_damage(
        &mut self,
        scale: f64,
        w: u32,
        h: u32,
        fresh: Option<rinch_dom::perf::FullRepaintReason>,
        has_previous: bool,
        attribute: bool,
    ) -> FrameDamage {
        use rinch_dom::perf::FullRepaintReason;
        // The overlays paint straight into the framebuffer after the
        // document, so no DOM node owns their pixels: their rects in the
        // frame on screen and in this one are added by hand. Both rects,
        // always, while an overlay is up — the ghost and the highlight are
        // translucent, so the pixels under them have to be repainted before
        // they are drawn again, even when they did not move (#173).
        let ghost_now = self.active_dnd.as_ref().and_then(|drag| {
            if !rinch_core::events::is_drag_ghost_visible() {
                return None;
            }
            let (tx, ty) = drag.ghost_translate(scale);
            // A GPU frame draws the scene and no pixmap, painted or not.
            let pixmap = match (self.presents_gpu_frames, drag.snapshot_software.painted()) {
                (true, _) => None,
                (false, ghost) => Some(ghost.map_or(peniko::kurbo::Rect::ZERO, |g| g.rect())),
            };
            Self::ghost_overlay_rect(tx, ty, pixmap, drag.snapshot_bounds, w, h)
        });
        let inspect_now = self
            .inspect_highlight
            .and_then(|hl| Self::inspect_overlay_rect(scale, hl, w, h));
        // The `title` tooltip's rect (#1646), the same way: drawn after
        // the document, so its old and new rects are named by hand.
        let tooltip_now = self
            .title_tooltip
            .shown
            .as_ref()
            .and_then(|t| t.tip.device_rect(scale, t.origin, w, h));

        // Why this frame repaints in full, if it does. The first reason
        // recorded before this paint wins over anything decided here.
        let invalidated = self.full_repaint_reason.take();
        let unattributed = std::mem::take(&mut self.repaint_unattributed);
        let whole_document = self
            .doc
            .as_ref()
            .is_some_and(|doc| doc.borrow().tree.damage.whole_document_damaged);
        let mut damage = rinch_dom::paint::DamageRegion::new(w as f64, h as f64);
        let mut by_node = None;
        let full = if let Some(reason) = fresh {
            Some(reason)
        } else if let Some(reason) = invalidated {
            Some(reason)
        } else if !has_previous {
            Some(FullRepaintReason::Invalidated)
        } else if whole_document {
            Some(FullRepaintReason::Restyle)
        } else {
            if let Some(doc) = &self.doc {
                let d = doc.borrow();
                if attribute && !unattributed {
                    let (region, nodes) = rinch_dom::paint::compute_damage_attributed(
                        &d.tree, scale, w as f64, h as f64,
                    );
                    damage = region;
                    by_node = Some(nodes);
                } else {
                    damage = rinch_dom::paint::compute_damage(&d.tree, scale, w as f64, h as f64);
                }
            }
            for r in [
                self.last_ghost_rect,
                ghost_now,
                self.last_inspect_rect,
                inspect_now,
                self.title_tooltip.last_rect,
                tooltip_now,
            ]
            .into_iter()
            .flatten()
            {
                damage.add(r);
            }
            if damage.is_full() {
                Some(FullRepaintReason::RegionTooLarge)
            } else if damage.is_empty() && unattributed {
                // Something marked the scene dirty without saying what it
                // changed, and nothing else named any damage: which pixels
                // moved is unknown, so all of them are repainted.
                Some(FullRepaintReason::Unattributed)
            } else {
                None
            }
        };

        // Drain paint_dirty_nodes now that the damage is known, and record
        // that their pixels are where their boxes now are.
        if let Some(doc) = &self.doc {
            doc.borrow_mut().tree.consume_paint_dirty();
        }
        FrameDamage {
            full,
            damage,
            ghost_now,
            inspect_now,
            tooltip_now,
            by_node: by_node.filter(|_| full.is_none()),
        }
    }

    /// The framebuffer rect the drag ghost can touch at translate `(tx, ty)`,
    /// clipped to the surface: `None` when it lands entirely off-screen.
    ///
    /// Device (physical) pixels, the space `compute_dirty_region` returns and
    /// `clear_rect_*` takes. The rect holds what the frame's painter writes:
    ///
    /// - Vello appends the snapshot's scene at the fractional translate, so
    ///   an edge at `x + 0.4` antialiases into the pixel past the box, and the
    ///   scene holds whatever the subtree paints past its box (an outline, a
    ///   shadow): `bounds` (`ActiveDrag::snapshot_bounds`);
    /// - a software frame (`pixmap` is `Some`) also blits the pixmap, whose
    ///   extent around the snapshot's origin is `pixmap`
    ///   (`SoftwareGhost::rect`), at the translate truncated to whole pixels.
    ///   An empty pixmap (none could be had) draws nothing: `None`. A GPU
    ///   frame (`pixmap` is `None`) draws the scene whatever became of the
    ///   pixmap, which it never blits (#3065).
    ///
    /// Both are rounded out to whole pixels. A rect cut to the truncated
    /// translate left a column of the ghost's right edge and a row of its
    /// bottom edge on screen at every place it moved from.
    #[cfg(software_shell)]
    fn ghost_overlay_rect(
        tx: f64,
        ty: f64,
        pixmap: Option<peniko::kurbo::Rect>,
        bounds: peniko::kurbo::Rect,
        dst_w: u32,
        dst_h: u32,
    ) -> Option<peniko::kurbo::Rect> {
        use peniko::kurbo::{Rect, Vec2};
        let surface = Rect::new(0.0, 0.0, dst_w as f64, dst_h as f64);
        let scene = bounds + Vec2::new(tx, ty);
        let drawn = match pixmap {
            Some(pixmap) if pixmap.is_zero_area() => return None,
            Some(pixmap) => scene.union(pixmap + Vec2::new(tx.trunc(), ty.trunc())),
            None => scene,
        };
        let r = drawn.expand().intersect(surface);
        if r.width() <= 0.0 || r.height() <= 0.0 {
            return None;
        }
        Some(r)
    }

    /// Blit premultiplied RGBA source pixels onto a destination buffer with
    /// alpha compositing (source-over). `dx`/`dy` can be negative for partially
    /// off-screen overlays.
    #[cfg(software_shell)]
    #[allow(clippy::too_many_arguments)]
    fn blit_drag_overlay(
        dst: &mut [u8],
        dst_w: u32,
        dst_h: u32,
        src: &[u8],
        src_w: u32,
        src_h: u32,
        dx: i32,
        dy: i32,
    ) {
        let dst_w = dst_w as i32;
        let dst_h = dst_h as i32;
        let src_w_i = src_w as i32;
        let src_h_i = src_h as i32;

        // Compute visible rectangle in source coordinates
        let sx0 = 0i32.max(-dx);
        let sy0 = 0i32.max(-dy);
        let sx1 = src_w_i.min(dst_w - dx);
        let sy1 = src_h_i.min(dst_h - dy);
        if sx0 >= sx1 || sy0 >= sy1 {
            return;
        }

        for sy in sy0..sy1 {
            let dest_y = (sy + dy) as u32;
            let src_row = (sy as u32 * src_w * 4) as usize;
            let dst_row = (dest_y * dst_w as u32 * 4) as usize;
            for sx in sx0..sx1 {
                let si = src_row + (sx as usize) * 4;
                let di = dst_row + ((sx + dx) as usize) * 4;
                let sa = src[si + 3] as u32;
                if sa == 0 {
                    continue;
                }
                if sa == 255 {
                    dst[di..di + 4].copy_from_slice(&src[si..si + 4]);
                } else {
                    // Source-over compositing (premultiplied alpha)
                    let inv_a = 255 - sa;
                    dst[di] = (src[si] as u32 + (dst[di] as u32 * inv_a + 127) / 255) as u8;
                    dst[di + 1] =
                        (src[si + 1] as u32 + (dst[di + 1] as u32 * inv_a + 127) / 255) as u8;
                    dst[di + 2] =
                        (src[si + 2] as u32 + (dst[di + 2] as u32 * inv_a + 127) / 255) as u8;
                    dst[di + 3] = (sa + (dst[di + 3] as u32 * inv_a + 127) / 255) as u8;
                }
            }
        }
    }

    /// Mark the scene as needing a repaint on the next frame, **without
    /// saying what changed**.
    ///
    /// The software renderer repaints only what the frame's damage names —
    /// the paint-dirty nodes and the overlays' rects — and a frame that names
    /// nothing keeps the pixels on screen. A caller of this method changed
    /// something none of those see (pixels drawn from outside the document), so
    /// if nothing else is damaged the next frame repaints in full and counts
    /// `repaint_full_unattributed`. A change the document already knows about —
    /// any `DomDocument` write, or a node pushed with
    /// `NodeTree::mark_paint_dirty` — needs only [`Self::request_repaint`].
    pub fn mark_scene_dirty(&mut self) {
        self.scene_dirty = true;
        self.repaint_unattributed = true;
    }

    /// Schedule a paint whose damage is already named: paint-dirty nodes, a
    /// removal's recorded rects, or an overlay rect `build_pixels` tracks
    /// itself (the drag ghost, the inspect highlight). An empty damage then
    /// means nothing on screen changed, and the frame keeps its pixels.
    pub fn request_repaint(&mut self) {
        self.scene_dirty = true;
    }

    /// Throw the software renderer's previous frame away, so the next frame
    /// repaints in full, and remember `reason` for the `repaint_full_*`
    /// counter. The first reason recorded before a paint wins.
    #[cfg(software_shell)]
    pub(crate) fn invalidate_previous_frame(&mut self, reason: rinch_dom::perf::FullRepaintReason) {
        self.has_previous_frame = false;
        self.full_repaint_reason.get_or_insert(reason);
    }

    /// Add `n` to one of the document's performance counters (no-op before a
    /// document is mounted). See [`rinch_dom::perf`].
    pub fn perf_add(&self, counter: rinch_dom::perf::Counter, n: u64) {
        if let Some(doc) = &self.doc {
            doc.borrow().tree.perf.add(counter, n);
        }
    }

    /// The window label of the document's `RINCH_PERF` lines (`window 3`;
    /// `None` for the main window, and before a document is mounted).
    #[cfg(feature = "windowing")]
    pub(crate) fn perf_label(&self) -> Option<String> {
        let doc = self.doc.as_ref()?;
        doc.borrow().tree.perf.label().map(str::to_owned)
    }

    /// End the current performance frame: fold in the document's own
    /// reactive work since the last call (its effects' runs, the signal
    /// writes made under it, the `ReRender`s it queued; #2798), then roll the
    /// document's counters over (see
    /// [`rinch_dom::perf::PerfCounters::end_frame`], which also prints the
    /// `RINCH_PERF` line). The work under no document is folded in too when
    /// this is the only document its thread counts, so a single window's
    /// frames read as the thread's; with several, it is the pass's
    /// (`[PERF] pass N`). The desktop shell calls this after each present and
    /// the embed context after each `update`. Returns the frame that ended.
    pub fn end_perf_frame(&mut self) -> Option<rinch_dom::perf::FrameStats> {
        use rinch_dom::perf::Counter;
        let doc = self.doc.as_ref()?;
        let key = doc.borrow().doc_key();
        let reactive = rinch_core::reactive::doc_reactive_counters(key);
        let rerender = doc_rerenders(key);
        let seen = std::mem::replace(&mut self.perf_reactive_seen, reactive);
        let rerender_seen = std::mem::replace(&mut self.perf_rerender_seen, rerender);
        let mut d = doc.borrow_mut();
        let perf = &mut d.tree.perf;
        perf.add(
            Counter::EffectRuns,
            reactive.effect_runs.wrapping_sub(seen.effect_runs),
        );
        perf.add(
            Counter::SignalNotifies,
            reactive.signal_notifies.wrapping_sub(seen.signal_notifies),
        );
        perf.add(
            Counter::RerenderEventsQueued,
            rerender.wrapping_sub(rerender_seen),
        );
        if unattributed_is_the_documents() {
            for (counter, n) in take_unattributed_perf() {
                perf.add(counter, n);
            }
        }
        Some(perf.end_frame())
    }

    /// The last completed performance frame (see [`Self::end_perf_frame`]).
    pub fn last_frame_perf(&self) -> rinch_dom::perf::FrameStats {
        self.doc
            .as_ref()
            .map(|d| d.borrow().tree.perf.last_frame())
            .unwrap_or_default()
    }

    /// Every counter since the last reset, the current frame included.
    pub fn total_perf(&self) -> rinch_dom::perf::FrameStats {
        self.doc
            .as_ref()
            .map(|d| d.borrow().tree.perf.total())
            .unwrap_or_default()
    }

    /// Zero the document's performance counters (current frame, last frame,
    /// total and frame count).
    pub fn reset_perf(&mut self) {
        let key = self.doc_key();
        self.perf_reactive_seen = rinch_core::reactive::doc_reactive_counters(key);
        self.perf_rerender_seen = doc_rerenders(key);
        if unattributed_is_the_documents() {
            let _ = take_unattributed_perf();
        }
        if let Some(doc) = &self.doc {
            doc.borrow_mut().tree.perf.reset();
        }
    }

    /// Check if there are dirty nodes that need repaint.
    ///
    /// A finished image decode counts, even though it dirties no node — see
    /// [`Self::has_pending_images`] — and so does a theme change not yet
    /// applied (`Self::theme_change_owed`). Every "is there anything to do?" gate in
    /// the workspace is one of these two predicates, so answering it here is
    /// what makes the drain reachable from *every* host (the desktop paint
    /// preamble and wake, the `AboutToWait` frame clock, the Android loop, an
    /// embedded `RinchContext::update`) instead of only from the ones that
    /// remembered to ask separately.
    pub fn has_dirty_nodes(&self) -> bool {
        self.doc
            .as_ref()
            .map(|doc| {
                let d = doc.borrow();
                !d.tree.invalidation.dirty_nodes.is_empty()
                    || d.tree.invalidation.styles_dirty
                    || Self::has_owed_scroll(&d)
                    || d.tree.has_deferred_minify()
            })
            .unwrap_or(false)
            || self.has_pending_images()
            || self.has_owed_editor_overlay_pass()
            || self.theme_change_owed()
            || self.system_fonts_owed()
            || self.reduced_motion_owed()
    }

    /// Whether a `NodeHandle::scroll_into_view` / `scroll_to_fraction` is
    /// queued and not yet applied (#1145). The request only queues on the tree
    /// and `apply_scroll_into_view` drains it inside `resolve_and_repaint`, so,
    /// like a decoded image, it is folded into both "is there anything to do?"
    /// predicates and the resolve short-circuit: a "jump to" button or a
    /// find-next asks for a scroll and changes nothing else, and used to wait
    /// for an unrelated change to lay the document out. The drain empties both
    /// queues whether or not a request found a scroll container, so a request
    /// that moves nothing does not keep a loop spinning.
    fn has_owed_scroll(d: &RinchDocument) -> bool {
        !d.tree.scroll.scroll_into_view_requests.is_empty()
            || !d.tree.scroll.scroll_to_fraction_requests.is_empty()
    }

    /// Whether an editor in this document is owed an overlay pass
    /// ([`crate::editor::overlay_pass_owed`]): its selection moved, or it asked
    /// to [`scroll_into_view`](crate::editor::EditorHandle::scroll_into_view),
    /// since the last pass. Neither dirties anything (a selection-only
    /// transaction changes no DOM; a reveal waits on the handle for a pass with
    /// geometry), so, like a decoded image, it is folded into both "is there
    /// anything to do?" predicates and the resolve short-circuit: an app may
    /// set a selection or ask for a scroll from an effect, a timer or a toolbar
    /// command, with no input event to run the pass for it (#922, #1001).
    fn has_owed_editor_overlay_pass(&self) -> bool {
        #[cfg(feature = "windowing")]
        {
            self.doc
                .as_ref()
                .is_some_and(|d| crate::editor::overlay_pass_owed(d.borrow().doc_key()))
        }
        #[cfg(not(feature = "windowing"))]
        {
            false
        }
    }

    /// Check if there are pending layout changes that need resolving
    /// before the next paint. Covers DOM mutations, style changes,
    /// structural changes that set layout_dirty directly, a decoded
    /// image waiting to be taken into the cache
    /// ([`Self::has_pending_images`]), and a theme change not yet applied
    /// (`Self::theme_change_owed`).
    pub fn has_pending_layout(&self) -> bool {
        self.doc
            .as_ref()
            .map(|doc| {
                let d = doc.borrow();
                !d.tree.invalidation.dirty_nodes.is_empty()
                    || d.tree.invalidation.styles_dirty
                    || d.tree.invalidation.layout_dirty
                    || Self::has_owed_scroll(&d)
                    || d.tree.has_deferred_minify()
            })
            .unwrap_or(false)
            || self.has_pending_images()
            || self.has_owed_editor_overlay_pass()
            || self.theme_change_owed()
            || self.system_fonts_owed()
            || self.reduced_motion_owed()
    }

    /// Whether a wake of the event loop that ran queued work — main-thread
    /// callbacks, cross-thread `Signal::send`s, native events — left this
    /// window anything to draw, so the shell asks for a frame.
    ///
    /// Asked of the document, not of the signals (#2608). A signal written by
    /// that work (a `Signal::send` from another thread) used to ask on its
    /// own, so one that nothing read, an effect that wrote nothing and a memo
    /// that answered the same value each presented the cached frame again:
    /// about 9.3 M instructions on the software renderer, a surface acquire
    /// and present on the GPU one. What a written signal changes on screen it
    /// changes through the document, and that leaves work pending here: a DOM
    /// or style write leaves layout pending, and paint-only state (a text
    /// selection, `request_repaint`, the ReRender's own resolve) marks the
    /// scene dirty.
    ///
    /// `deferred_ran`: whether the wake ran work another thread sent this app
    /// (#328) — a plain `<input>` paste, which dirties the field it pastes
    /// into with no layout change. The desktop shell's `proxy_wake_up` and
    /// `monitors_changed` and the `testing` harness all decide here.
    // Only the desktop shell and the tests ask it; the embed and web
    // builds drive frames their own way.
    #[cfg_attr(not(feature = "windowing"), allow(dead_code))]
    pub(crate) fn wake_wants_frame(&self, deferred_ran: bool) -> bool {
        deferred_ran || self.scene_dirty || self.has_pending_layout()
    }

    /// The framebuffer rect `paint_inspect_overlay` touches for `highlight`
    /// (logical x, y, w, h), in device pixels and clamped to the `w` x `h`
    /// surface: the box grown by its 1px stroke plus a pixel of anti-aliasing.
    /// `None` when that lands entirely off the surface.
    #[cfg(software_shell)]
    fn inspect_overlay_rect(
        scale: f64,
        highlight: (f32, f32, f32, f32),
        w: u32,
        h: u32,
    ) -> Option<peniko::kurbo::Rect> {
        let (x, y, hw, hh) = highlight;
        let reach = scale.ceil() + 1.0;
        let r = peniko::kurbo::Rect::new(
            x as f64 * scale - reach,
            y as f64 * scale - reach,
            (x + hw) as f64 * scale + reach,
            (y + hh) as f64 * scale + reach,
        )
        .intersect(peniko::kurbo::Rect::new(0.0, 0.0, w as f64, h as f64));
        (r.width() > 0.0 && r.height() > 0.0).then_some(r)
    }

    /// Paint a semi-transparent inspect highlight overlay on the given painter.
    fn paint_inspect_overlay(
        painter: &mut dyn Painter,
        scale: f64,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) {
        use peniko::color::AlphaColor;
        use peniko::kurbo::{Affine, Rect, Stroke};
        use rinch_dom::paint::painter::PaintShape;

        let s = scale;
        let rect = Rect::new(
            (x as f64) * s,
            (y as f64) * s,
            ((x + w) as f64) * s,
            ((y + h) as f64) * s,
        );
        let shape = PaintShape::Rect(rect);

        // Semi-transparent blue fill
        let fill_color = AlphaColor::new([66.0 / 255.0, 133.0 / 255.0, 244.0 / 255.0, 0.3]);
        painter.fill_color(peniko::Fill::NonZero, Affine::IDENTITY, fill_color, &shape);

        // 1px blue border
        let border_color = AlphaColor::new([66.0 / 255.0, 133.0 / 255.0, 244.0 / 255.0, 0.8]);
        let stroke = Stroke::new(1.0 * s);
        painter.stroke_color(&stroke, Affine::IDENTITY, border_color, &shape);
    }

    // ── Input keyboard handling ─────────────────────────────────────────
    // Routes editing commands through EditableState<StringDocument> for
    // proper cursor tracking, selection, and undo support.

    /// The focused input's handler id, **if its handler is still registered**.
    ///
    /// Disposing a scope frees the event handlers it owns (issue #141), so this
    /// cached id dangles the instant the focused `<input>`'s branch is torn down
    /// — a modal closing, an `if` flipping, a `for` item being removed. Every
    /// consumer below then fails silently: `dispatch_input_event` returns a
    /// `false` nobody reads, `update_focused_input_dom_value` matches no node so
    /// the DOM stops tracking `focused_input_value`, and the window keeps IME
    /// enabled for an element that no longer exists.
    ///
    /// So a miss self-heals by dropping focus entirely, mirroring what
    /// `FocusTarget::Editor` already does when its container is unmounted. That
    /// also clears `focused_input_node_id`, which matters: it is a slab index,
    /// and a recycled one would aim the caret/value attribute writes at an
    /// unrelated element.
    ///
    /// A **disabled** field is inert here too, and that is the third leg of
    /// issue #315. The focus-side fixes (the Tab collector, the mousedown
    /// claim) stop you *reaching* a field that was disabled when you got there;
    /// only this one covers a field that goes disabled **while focused** — a
    /// reactive `disabled` prop re-rendering under a live caret — which would
    /// otherwise stay fully typable. Every key command funnels through
    /// [`Self::handle_input_edit_command`] or lands here directly
    /// ([`Self::handle_enter`]'s commit), so one guard covers them all.
    ///
    /// The claim is **released**, through
    /// [`Self::release_focus_for_disabled`] — which is what a browser does
    /// (focus moves to the body) — but without the `data-onchange` commit a
    /// normal blur would fire, because a control going disabled is not the
    /// user committing an edit. Keeping an inert claim instead would leave a
    /// `:focus` ring on a control that owns no keyboard, keep the OS IME
    /// enabled and its candidate box parked on it (`ime_state` reports
    /// `enabled: true` for any `FocusTarget::Input`), and keep
    /// `has_focused_input()` answering `true`, which is what an embed host
    /// routes its keyboard on.
    ///
    /// Must be called with no outstanding borrow of `self.doc` — `set_focus_target`
    /// writes DOM attributes.
    ///
    /// The answer is the field's `oninput` handler, itself an `Option`: a text
    /// control the app does not listen to (issue #2585) is a live field with
    /// no handler, `Some(None)`. Having no handler to probe, its liveness is
    /// its node's: still in the tree and still a text field with no
    /// `data-oninput` — what a recycled slot would not be.
    fn live_focused_input_handler(&mut self) -> Option<Option<usize>> {
        let node_id = self.focused_input_node_id?;
        match self.focused_input_handler_id {
            Some(handler_id) => {
                if !events::has_input_handler(events::EventHandlerId(handler_id)) {
                    tracing::debug!(
                        "focused input handler {handler_id} was freed with its scope; dropping focus"
                    );
                    self.set_focus_target(FocusTarget::None);
                    return None;
                }
            }
            None => {
                let still_a_field = self.doc.as_ref().is_some_and(|doc| {
                    let d = doc.borrow();
                    d.tree.get(node_id).and_then(Self::text_field_handler) == Some(None)
                });
                if !still_a_field {
                    tracing::debug!(
                        "focused text field {node_id} is no longer one; dropping focus"
                    );
                    self.set_focus_target(FocusTarget::None);
                    return None;
                }
            }
        }
        if self.focused_input_is_disabled() {
            self.release_focus_for_disabled();
            return None;
        }
        Some(self.focused_input_handler_id)
    }

    /// Whether the field currently holding the input claim is disabled — by its
    /// own attribute or by an enclosing `<fieldset disabled>`.
    fn focused_input_is_disabled(&self) -> bool {
        let Some(node_id) = self.focused_input_node_id else {
            return false;
        };
        let Some(doc) = &self.doc else { return false };
        let d = doc.borrow();
        Self::node_is_disabled_in_tree(&d.tree, node_id)
    }

    /// Whether the field currently holding the input claim is read-only.
    fn focused_input_is_readonly(&self) -> bool {
        let Some(node_id) = self.focused_input_node_id else {
            return false;
        };
        let Some(doc) = &self.doc else { return false };
        let d = doc.borrow();
        d.tree.get(node_id).is_some_and(Self::node_is_readonly)
    }

    /// Central dispatch: execute an EditCommand on the focused input's EditableState.
    fn handle_input_edit_command(&mut self, cmd: EditCommand) {
        let Some(handler_id) = self.live_focused_input_handler() else {
            return;
        };
        // A read-only field still focuses, moves its caret, selects and copies
        // — it only refuses to change. So the gate is per *command*, not per
        // field, and `EditCommand::mutates_text` is the exhaustive answer.
        if cmd.mutates_text() && self.focused_input_is_readonly() {
            return;
        }
        // Without the `clipboard` feature there is nowhere to cut *to*: a Cut
        // would delete the selection and copy it nowhere (issue #823). It does
        // nothing instead — the rich-text editor's Cut arms, and the context
        // menu's greyed Cut row, say the same. Every route to a plain
        // control's Cut (the chord, the menu item, `perform_text_edit`) ends
        // here.
        #[cfg(not(feature = "clipboard"))]
        if matches!(cmd, EditCommand::Cut) {
            return;
        }
        // The edit applies to what the field displays: adopt any `value` write
        // that landed since the last sync (issue #238).
        self.adopt_focused_input_value_from_dom();
        // A single-line field folds the line breaks of what is inserted into
        // it, as Chrome's `<input>` does (issue #824); a `<textarea>` keeps
        // them. What folds away entirely (a lone `\n`) still replaces a
        // selection, and at a caret is no edit at all.
        let cmd = match cmd {
            EditCommand::InsertText(text) => EditCommand::InsertText(self.insertable_text(text)),
            EditCommand::Paste(text) => EditCommand::Paste(self.insertable_text(text)),
            other => other,
        };
        let edited_node = self.focused_input_node_id;
        let Some(state) = self.focused_input_state.as_mut() else {
            return;
        };
        if let EditCommand::InsertText(text) | EditCommand::Paste(text) = &cmd
            && text.is_empty()
            && state.selection.is_cursor()
        {
            return;
        }

        // The command and whatever its own `oninput` rewrites in answer to it
        // are one undo step (issue #288). Otherwise undoing a keystroke in a
        // normalizing field restores the raw text the handler is about to
        // rewrite again — a fresh edit, which clears the redo stack — and the
        // user can never undo past it. Undo and redo push nothing (the mark
        // does not move), so after one of them only its handler's rewrite is
        // grouped: a step of its own.
        let replays_history = matches!(cmd, EditCommand::Undo | EditCommand::Redo);
        let old_text = state.document.to_text();
        let group = state.undo_stack.mark();
        let clipboard_text = state.execute(cmd);
        let new_text = state.document.to_text();

        // Handle clipboard output (Copy/Cut)
        if let Some(text) = clipboard_text {
            #[cfg(feature = "clipboard")]
            {
                let _ = crate::clipboard::copy_text(&text);
            }
            let _ = text;
        }

        // Anything the command put on the undo stack is the user's edit, and
        // sets the dirty value flag even when the text came out unchanged
        // (#1186); a changed text sets it through the sync below.
        let edited = state.undo_stack.mark() != group;

        // Sync value to our buffer
        self.focused_input_value = new_text.clone();
        if edited {
            self.mark_focused_input_edited();
        }
        self.sync_input_cursor_to_dom();

        // Fire oninput if text changed (a field with no handler, #2585, has
        // nobody to tell; everything else below applies to it alike).
        if new_text != old_text {
            if let Some(handler_id) = handler_id {
                events::dispatch_input_event(events::EventHandlerId(handler_id), new_text);
            }
            // Effects flush synchronously inside the dispatch: a controlled
            // input's `value_fn` (or a normalizing handler) may just have
            // rewritten the value. Adopt it now, so the rewrite is what the
            // next keystroke edits and what the caret is placed in — not the
            // stale text that would otherwise be painted back over it on the
            // next sync (issue #238).
            self.adopt_focused_input_rewrite_from_dom();
            // The edited words are checked once typing pauses (#2862).
            if let Some(node) = edited_node
                && self.focused_input_node_id == edited_node
                && rinch_spell::runtime::is_active()
            {
                let value = self.focused_input_value.clone();
                self.spell_user_edit(node, &value);
            }
            // Only on the same field: a handler that moved focus has handed
            // the keyboard to another field's state, which the mark is not of.
            if self.focused_input_node_id == edited_node
                && let Some(state) = self.focused_input_state.as_mut()
            {
                if !replays_history && state.document.to_text() == old_text {
                    // The handler rejected the keystroke — wrote the field
                    // back to what it showed before. Nothing happened, so
                    // nothing is left to undo: drop the keystroke and its
                    // rewrite rather than leave a step Ctrl+Z spends on no
                    // change. (Its push has cleared redo, as the browser's
                    // script write clears the whole history.)
                    let _ = state.undo_stack.take_since(group);
                } else {
                    state.group_undo_since(group);
                }
            }
        }
    }

    /// The text the focused field takes when the user inserts `text` — a
    /// paste, an IME commit, a key's text (issue #824). A single-line field
    /// (anything but a `<textarea>`, the one control whose value holds a
    /// line break — [`Self::node_is_textarea`]) folds line breaks the way
    /// Chrome does: an inner `\r\n`, `\r` or `\n` is one space, trailing
    /// ones are dropped ([`rinch_editable::single_line_insert`]). A
    /// `<textarea>`, or no focused field, takes `text` as it is.
    ///
    /// [`Self::handle_input_edit_command`] applies it to every insertion, so
    /// the clipboard, the IME and typed text all reach it. Android's soft
    /// keyboard also applies it to a whole committed text before splitting
    /// it into one key per character (`apply_ime_action`): one character at
    /// a time, an inner `\n` would look trailing and vanish.
    pub(crate) fn insertable_text(&self, text: String) -> String {
        if !matches!(self.focus_target, FocusTarget::Input(_)) || self.focused_input_is_multiline()
        {
            return text;
        }
        match rinch_editable::single_line_insert(&text) {
            std::borrow::Cow::Borrowed(_) => text,
            std::borrow::Cow::Owned(folded) => folded,
        }
    }

    fn handle_text_input(&mut self, text: &str) {
        if self.focused_input_state.is_some() {
            self.handle_input_edit_command(EditCommand::InsertText(text.to_string()));
        } else if let Some(Some(handler_id)) = self.live_focused_input_handler() {
            // Fallback for inputs without EditableState (shouldn't happen)
            self.focused_input_value.push_str(text);
            let value = self.focused_input_value.clone();
            self.update_focused_input_dom_value(handler_id, &value);
            events::dispatch_input_event(events::EventHandlerId(handler_id), value);
        }
    }
    fn handle_backspace(&mut self) {
        if self.focused_input_state.is_some() {
            self.handle_input_edit_command(EditCommand::DeleteBackward);
        } else if let Some(Some(handler_id)) = self.live_focused_input_handler() {
            self.focused_input_value.pop();
            let value = self.focused_input_value.clone();
            self.update_focused_input_dom_value(handler_id, &value);
            events::dispatch_input_event(events::EventHandlerId(handler_id), value);
        }
    }
    /// A caret or delete key in the focused text field, through the
    /// platform's text keymap ([`text_key_action`], issue #951).
    ///
    /// In a password field a word is the whole value, as in Chrome (155,
    /// measured for the deletes; Blink's selection modifier moves by line
    /// there): a word delete deletes to the value's start or end and a word
    /// move goes there, so neither reveals where the spaces are.
    ///
    /// Answers whether the key was used (`RinchApp::key_down_unused`, #3062):
    /// it extended the read-only selection, or a text field holds the keyboard
    /// and the keymap gives the key a caret or delete action there. With no
    /// field and no selection to extend, nothing below acts.
    fn handle_text_key(&mut self, key: KeyCode, modifiers: Modifiers) -> bool {
        let Some(action) = text_key_action(self.text_keymap, key, modifiers) else {
            return false;
        };
        // With no field holding the keyboard, a Shift chord extends the
        // read-only selection (#2953).
        // Alt is no text chord on Windows and Linux (Alt+Arrow is a
        // browser's history keys): Chrome 158 extends nothing with it.
        if let TextKeyAction::Move {
            motion,
            extend: true,
        } = action
            && !(self.text_keymap == TextKeymap::Standard && modifiers.alt)
            && self.live_focused_input_handler().is_none()
            && self.extend_text_selection_by_key(motion)
        {
            return true;
        }
        if self.live_focused_input_handler().is_none() {
            return false;
        }
        let password = self.focused_input_is_password();
        match action {
            TextKeyAction::Move { motion, extend } => {
                let motion = match motion {
                    TextMotion::WordLeft if password => TextMotion::LineStart,
                    TextMotion::WordRight if password => TextMotion::LineEnd,
                    motion => motion,
                };
                self.move_input_caret(motion, extend)
            }
            TextKeyAction::DeleteBackward { word: false } => self.handle_backspace(),
            TextKeyAction::DeleteBackward { word: true } => {
                self.handle_input_edit_command(if password {
                    EditCommand::DeleteToLineStart
                } else {
                    EditCommand::DeleteWordBackward
                })
            }
            TextKeyAction::DeleteForward { word } => {
                self.handle_input_edit_command(match (word, password) {
                    (false, _) => EditCommand::DeleteForward,
                    (true, false) => EditCommand::DeleteWordForward,
                    (true, true) => EditCommand::DeleteToLineEnd,
                })
            }
            TextKeyAction::Inert | TextKeyAction::ScrollPage { .. } => return false,
        }
        true
    }
    /// Whether the focused text field is an `<input type="password">`.
    fn focused_input_is_password(&self) -> bool {
        let Some(node_id) = self.focused_input_node_id else {
            return false;
        };
        let Some(doc) = &self.doc else { return false };
        let d = doc.borrow();
        d.tree.get(node_id).is_some_and(|n| {
            n.tag() == Some("input")
                && n.attributes()
                    .get("type")
                    .is_some_and(|t| t.eq_ignore_ascii_case("password"))
        })
    }
    /// Move the focused field's caret; `extend` (Shift) keeps the anchor.
    fn move_input_caret(&mut self, motion: TextMotion, extend: bool) {
        let command = |select, mv| if extend { select } else { mv };
        match motion {
            TextMotion::CharLeft => self
                .handle_input_edit_command(command(EditCommand::SelectLeft, EditCommand::MoveLeft)),
            TextMotion::CharRight => self.handle_input_edit_command(command(
                EditCommand::SelectRight,
                EditCommand::MoveRight,
            )),
            TextMotion::WordLeft => self.handle_input_edit_command(command(
                EditCommand::SelectWordLeft,
                EditCommand::MoveWordLeft,
            )),
            TextMotion::WordRight => self.handle_input_edit_command(command(
                EditCommand::SelectWordRight,
                EditCommand::MoveWordRight,
            )),
            TextMotion::LineStart => self.handle_line_edge(false, extend, false),
            TextMotion::LineEnd => self.handle_line_edge(true, extend, false),
            TextMotion::DocStart => self.handle_line_edge(false, extend, true),
            TextMotion::DocEnd => self.handle_line_edge(true, extend, true),
            TextMotion::LineUp => self.handle_vertical_arrow(false, extend),
            TextMotion::LineDown => self.handle_vertical_arrow(true, extend),
            // A field is not routed Page Up / Down (`handle_text_key`'s
            // callers name its keys); only the rich editor pages (#2020).
            TextMotion::PageUp | TextMotion::PageDown => {}
        }
    }
    /// Enter in a focused text control.
    ///
    /// `shift` is what separates a `<textarea>`'s two meanings for the key —
    /// see the newline block below. An `<input>` ignores it.
    ///
    /// Answers whether Enter did something (`RinchApp::key_down_unused`,
    /// #3062): fired the field's change or submit handler, or inserted a line
    /// break. Enter in a field that listens for neither, or with no field
    /// focused, is unused.
    fn handle_enter(&mut self, shift: bool) -> bool {
        // Check if a text input is focused and has onchange/onsubmit handlers.
        // Probe liveness first: with a freed id the block below still runs, the
        // node lookups match nothing, and Enter is swallowed rather than falling
        // through to the global handlers (issue #141).
        if self.live_focused_input_handler().is_none() {
            return false;
        }
        // Enter is a commit boundary but not an edit command, so neither of
        // `handle_input_edit_command`'s adopts has run: pull in any pending
        // `value` write first, so the change gate below compares — and the
        // payload carries — the text the field actually displays (issue #238).
        self.adopt_focused_input_value_from_dom();
        // Resolve the focused input's node: the stored id, else a linear scan
        // for the node carrying the focused oninput handler.
        let node_id = self.focused_input_node_id.or_else(|| {
            let doc = self.doc.as_ref()?;
            let d = doc.borrow();
            d.tree.nodes.iter().find_map(|(id, node)| {
                node.attributes()
                    .get("data-oninput")
                    .and_then(|s| s.parse::<usize>().ok())
                    .filter(|&h| Some(h) == self.focused_input_handler_id)
                    .map(|_| id)
            })
        });
        // Resolve the change handler (walking up: `change` bubbles on the web,
        // so a delegating ancestor's handler counts — the desktop matches),
        // the commit payload, and the control's tag. `data-onsubmit` is
        // deliberately resolved AFTER the change dispatch below: a change
        // handler may re-render the input, freeing and re-registering the
        // submit handler, and dispatching the stale id would silently eat
        // Enter (#244 review).
        let (change_handler_id, change_payload, is_textarea) = match (node_id, &self.doc) {
            (Some(nid), Some(doc)) => {
                let d = doc.borrow();
                (
                    Self::input_attr_handler_up(&d.tree, nid, "data-onchange"),
                    rinch_dom::form_control::control_value(&d.tree.nodes, nid)
                        .map(|v| v.into_owned()),
                    Self::node_is_textarea(&d.tree, nid),
                )
            }
            _ => (None, None, false),
        };

        // Enter is an explicit commit (issue #226) for single-line inputs: fire
        // `data-onchange` before `data-onsubmit` — HTML orders change before
        // submit — and only if the value changed since the gesture began. A
        // `<textarea>` is exempt: browsers never fire change on Enter there,
        // so its gesture (and baseline) runs until blur.
        let mut used = false;
        if !is_textarea
            && self.focused_input_value != self.focused_input_baseline
            && let Some(hid) = change_handler_id
            && events::has_input_handler(events::EventHandlerId(hid))
        {
            used = true;
            // Payload: the live `value` attribute — what the field displays and
            // what the web backend delivers — falling back to the keystroke
            // buffer. The buffer-vs-baseline gate above stays authoritative for
            // "did the user change anything".
            let payload = change_payload.unwrap_or_else(|| self.focused_input_value.clone());
            events::dispatch_input_event(events::EventHandlerId(hid), payload);
            // A controlled change handler may have rewritten the value (e.g. a
            // normalize-on-commit); pull the rewrite into the editable state
            // (a no-op when nothing was rewritten, so the caret stays put).
            self.adopt_focused_input_value_from_dom();
        }
        // Post-change submit resolution — see the comment above. Resolved by
        // walking **up**, like `data-onchange`: the web backend's keydown
        // delegation fires the nearest ancestor's `data-onsubmit`, so a field
        // wrapped in a submitting container has to mean the same thing here —
        // all the more now that the fallback is an insert rather than a
        // no-op. A freed id is no handler at all (issue #141): dispatching it
        // would swallow Enter, and in a `<textarea>` that means no line break
        // can be typed until the field re-renders.
        let submit_handler_id = node_id
            .and_then(|nid| {
                let doc = self.doc.as_ref()?;
                let d = doc.borrow();
                Self::input_attr_handler_up(&d.tree, nid, "data-onsubmit")
            })
            .filter(|&hid| events::has_click_handler(events::EventHandlerId(hid)));

        // A `<textarea>` is the one control where Enter has a second meaning:
        // insert a line break. Which of the two it takes follows the web
        // backend's keydown delegation (`rinch-web`'s `event_delegation`), so
        // one rsx! tree reads the same in a browser and on a phone:
        //
        //   * Shift+Enter always inserts. It is the escape hatch out of a
        //     submit, and the idiom every chat composer has taught; the web
        //     backend leaves it to the browser, which inserts.
        //   * A plain Enter submits when the author put `data-onsubmit` on the
        //     field — declaring that Enter means send — and inserts when they
        //     did not. Without this second half a `<textarea>` with no submit
        //     handler swallows the key and no line break can be typed at all.
        //
        // An `<input>` is untouched by any of it: a line break is not
        // representable in a single-line value, so Enter there stays a commit
        // (and Shift+Enter with it — leaving a modifier that does nothing at
        // all would be a regression bought for nothing).
        //
        // A composition in flight is nobody's line break: the preedit is not in
        // the document yet, and the painter splices it into `value` at
        // `data-cursor-pos`, so inserting here would move the caret out from
        // under the composition and drop the `\n` in the middle of it. The web
        // backend skips its Enter path on `isComposing` for the same reason —
        // that Enter belongs to the IME, confirming the candidate.
        let insert_newline = is_textarea
            && self.focused_input_preedit.is_none()
            && (shift || submit_handler_id.is_none());

        if insert_newline {
            // Through the ordinary edit path, so the break is one undo step,
            // carries the caret and fires `oninput` exactly as a typed
            // character does — on the web a line break *is* an input event
            // (`inputType: insertLineBreak`), not a separate kind of edit.
            // A read-only `<textarea>` refuses the edit.
            used |= !self.focused_input_is_readonly();
            self.handle_input_edit_command(EditCommand::InsertNewline);
        } else if let Some(handler_id) = submit_handler_id {
            used = true;
            events::dispatch_event(events::EventHandlerId(handler_id));

            // After onsubmit, the handler may have changed the signal (e.g., cleared it).
            // Re-read the value and adopt it into the editable state.
            self.adopt_focused_input_value_from_dom();
        }
        if !is_textarea {
            // Enter committed: the gesture measures from here on, so the
            // eventual real blur doesn't re-fire an already-committed change.
            // (A textarea never committed — its gesture continues.)
            self.focused_input_baseline = self.focused_input_value.clone();
        }
        used
    }
    /// ArrowUp / ArrowDown in the focused text field (issue #307).
    ///
    /// A `<textarea>` moves one **visual** line — a soft-wrapped line counts,
    /// as in a browser — over the Parley layout the field is hit-tested and
    /// painted with ([`Self::input_text_layout`], the one builder a click and
    /// the caret rect share; a third would be free to disagree with them, which
    /// is #320). The caret aims at a horizontal goal kept across consecutive
    /// vertical moves ([`Self::input_vertical_goal`]). Off the first line
    /// ArrowUp goes to the start of the text and off the last line ArrowDown to
    /// its end, which is also all a single-line `<input>` does — Chrome on Linux
    /// and Windows. Shift moves the head and keeps the anchor; without it a
    /// selection collapses and moves from its start (up) or its end (down), as
    /// Blink's `SelectionModifier` does.
    ///
    /// `type="number"` is left alone: a browser steps the value there, and a
    /// caret jump would be a third meaning rather than either one.
    ///
    /// Not an [`EditCommand`]: `EditableState`'s `MoveUp`/`MoveDown` count
    /// logical (`\n`) lines in columns, and the question here is geometric.
    /// The outcome goes through the same adopt → move → sync sequence
    /// [`Self::handle_input_edit_command`] runs for a caret move.
    fn handle_vertical_arrow(&mut self, down: bool, shift: bool) {
        if self.live_focused_input_handler().is_none() {
            return;
        }
        let Some(node_id) = self.focused_input_node_id else {
            return;
        };
        let Some(doc) = self.doc.clone() else { return };
        let (is_textarea, is_number) = {
            let d = doc.borrow();
            let node = d.tree.get(node_id);
            (
                node.and_then(|n| n.tag()) == Some("textarea"),
                node.and_then(|n| n.attributes().get("type"))
                    .is_some_and(|t| t.eq_ignore_ascii_case("number")),
            )
        };
        if is_number {
            return;
        }
        // Move within what the field displays (issue #238).
        self.adopt_focused_input_value_from_dom();
        let Some(state) = self.focused_input_state.as_ref() else {
            return;
        };
        let selection = state.selection.clone();
        let len = state.document.text_length();
        let origin = if shift || selection.is_cursor() {
            selection.head.0
        } else if down {
            selection.end().0
        } else {
            selection.start().0
        };
        // The head's affinity places it on its line; a move from the other
        // end of a selection measures that end downstream.
        let origin_affinity = if origin == selection.head.0 {
            self.focused_input_caret_affinity(node_id)
        } else {
            rinch_core::dom::CaretAffinity::Downstream
        };
        let past_the_edge = if down { len } else { 0 };
        let mut affinity = rinch_core::dom::CaretAffinity::Downstream;

        let mut goal_x = None;
        let target = if is_textarea {
            // The goal carries over only when nothing has touched the field's
            // caret or text since the last vertical move (read after the
            // adopt above, which bumps the generation if it took a write).
            let generation = self.input_caret_generation.get();
            let carried = self
                .input_vertical_goal
                .filter(|&(n, g, _)| n == node_id && g == generation)
                .map(|(.., x)| x);
            let d = doc.borrow();
            match Self::input_text_layout(
                &d.tree,
                &mut self.hit_test_font_cx,
                &mut self.hit_test_layout_cx,
                node_id,
            ) {
                Some(it) => {
                    let (target, x) = Self::vertical_move_target(
                        &it.layout,
                        &it.value,
                        origin,
                        origin_affinity,
                        down,
                        carried,
                    );
                    goal_x = Some(x);
                    match target {
                        Some((offset, side)) => {
                            affinity = side;
                            offset
                        }
                        None => past_the_edge,
                    }
                }
                // An empty value: nothing to lay out, and both ends are 0.
                None => past_the_edge,
            }
        } else {
            past_the_edge
        };

        let Some(state) = self.focused_input_state.as_mut() else {
            return;
        };
        let target = target.min(len);
        state.selection = if shift {
            Selection::new(selection.anchor, target)
        } else {
            Selection::cursor(target)
        };
        self.pending_input_caret_affinity.set(affinity);
        self.sync_input_cursor_to_dom();
        let generation = self.input_caret_generation.get();
        self.input_vertical_goal = goal_x.map(|x| (node_id, generation, x));
    }

    /// The visual lines of `layout`: each line's block-axis extent and the
    /// byte range of text it holds. Shared by the vertical moves (#307) and
    /// Home/End (#933), so the two agree on what a line is.
    fn input_visual_lines(
        layout: &parley::layout::Layout<peniko::Brush>,
    ) -> Vec<(f32, f32, std::ops::Range<usize>)> {
        layout
            .lines()
            .map(|l| {
                let m = l.metrics();
                (m.block_min_coord, m.block_max_coord, l.text_range())
            })
            .collect()
    }

    /// The index into `lines` of the visual line a caret at byte `origin`
    /// with `affinity` paints on, and the caret's x — as paint draws the caret
    /// (#941): at a soft-wrap point a downstream caret is at the start of the
    /// lower line, an upstream one at the end of the upper line. `None` for a
    /// layout with no lines.
    fn input_caret_line(
        layout: &parley::layout::Layout<peniko::Brush>,
        lines: &[(f32, f32, std::ops::Range<usize>)],
        origin: usize,
        affinity: rinch_core::dom::CaretAffinity,
    ) -> (Option<usize>, f32) {
        use parley::layout::{Affinity, Cursor};
        let affinity = match affinity {
            rinch_core::dom::CaretAffinity::Downstream => Affinity::Downstream,
            rinch_core::dom::CaretAffinity::Upstream => Affinity::Upstream,
        };
        let geometry = Cursor::from_byte_index(layout, origin, affinity).geometry(layout, 0.0);
        let mid_y = ((geometry.y0 + geometry.y1) / 2.0) as f32;
        let line = lines
            .iter()
            .position(|(top, bottom, _)| mid_y >= *top && mid_y < *bottom)
            .or_else(|| lines.len().checked_sub(1));
        (line, geometry.x0 as f32)
    }

    /// Where a vertical move from byte `origin` (drawn with
    /// `origin_affinity`) lands in `layout`: the byte offset nearest `goal_x`
    /// (or `origin`'s own x) on the visual line above or below, with the
    /// affinity that draws it there, or `None` when there is no such line.
    /// Also returns the x it aimed at, which is the goal the next move keeps.
    fn vertical_move_target(
        layout: &parley::layout::Layout<peniko::Brush>,
        text: &str,
        origin: usize,
        origin_affinity: rinch_core::dom::CaretAffinity,
        down: bool,
        goal_x: Option<f32>,
    ) -> (Option<(usize, rinch_core::dom::CaretAffinity)>, f32) {
        use parley::layout::Cursor;
        let lines = Self::input_visual_lines(layout);
        let (current, origin_x) = Self::input_caret_line(layout, &lines, origin, origin_affinity);
        let x = goal_x.unwrap_or(origin_x);
        let Some(current) = current else {
            return (None, x);
        };
        let target_line = if down {
            current + 1
        } else {
            match current.checked_sub(1) {
                Some(line) => line,
                None => return (None, x),
            }
        };
        let Some((top, bottom, range)) = lines.get(target_line) else {
            return (None, x);
        };
        let offset = Cursor::from_point(layout, x, (top + bottom) / 2.0).index();
        // Never inside a grapheme cluster (#1684).
        let offset = rinch_dom::text_query::snap_to_grapheme_boundary(layout, text, offset, x);
        // Landing on a soft-wrapped line's end — its wrap point, after any
        // space hung there, which is also the next line's start — is an
        // upstream caret, drawn at the end of this line (#941; Chrome 153).
        // (A hard break's `\n` sits between the two, so its line never meets
        // this.)
        if let Some((_, _, next)) = lines.get(target_line + 1)
            && offset >= next.start
            && next.start > range.start
        {
            return (
                Some((next.start, rinch_core::dom::CaretAffinity::Upstream)),
                x,
            );
        }
        (
            Some((offset, rinch_core::dom::CaretAffinity::Downstream)),
            x,
        )
    }

    /// The start (`end = false`) or end (`end = true`) of the visual line a
    /// caret at byte `origin` with `affinity` paints on, in `layout` (issue
    /// #933), with the affinity the caret takes there. A line's start is
    /// downstream. A line a hard break ends — decided by Parley's break
    /// reason, as [`rinch_dom::text_query::visual_line_range`] decides it for
    /// the rich editor (#1107): `\n`, U+2028, U+2029, a lone `\r`, … — ends
    /// before its break, downstream. A soft-wrapped line ends at its wrap
    /// point, after any hung space, which is the next line's start: an
    /// upstream caret, drawn at the end of this line (#941, Chrome 153). The
    /// last line ends with the text. `None` for a layout with no lines.
    ///
    /// The line is found by [`Self::input_caret_line`] (the caret's middle),
    /// not `visual_line_range`'s caret-top test: with a declared
    /// `line-height` the caret's top sits above its line box, which that test
    /// reads as the line before.
    fn visual_line_edge(
        layout: &parley::layout::Layout<peniko::Brush>,
        origin: usize,
        affinity: rinch_core::dom::CaretAffinity,
        end: bool,
    ) -> Option<(usize, rinch_core::dom::CaretAffinity)> {
        use parley::layout::{BreakReason, Cluster};
        use rinch_core::dom::CaretAffinity::{Downstream, Upstream};
        let lines = Self::input_visual_lines(layout);
        let current = Self::input_caret_line(layout, &lines, origin, affinity).0?;
        let line = layout.get(current)?;
        let range = line.text_range();
        if !end {
            return Some((range.start, Downstream));
        }
        if line.break_reason() == BreakReason::Explicit
            && range.end > range.start
            && let Some(cluster) = Cluster::from_byte_index(layout, range.end - 1)
            && cluster.is_hard_line_break()
        {
            return Some((cluster.text_range().start.max(range.start), Downstream));
        }
        let wraps = range.end > range.start && current + 1 < lines.len();
        Some((range.end, if wraps { Upstream } else { Downstream }))
    }

    /// The affinity of the focused field `node_id`'s caret, as the last sync
    /// wrote it (#941).
    fn focused_input_caret_affinity(&self, node_id: u64) -> rinch_core::dom::CaretAffinity {
        self.doc
            .as_ref()
            .and_then(|doc| {
                doc.borrow()
                    .tree
                    .get(node_id)
                    .map(rinch_dom::form_control::caret_affinity)
            })
            .unwrap_or(rinch_core::dom::CaretAffinity::Downstream)
    }

    /// Home / End in the focused text field (issue #933).
    ///
    /// A `<textarea>` goes to the start or end of the caret's **visual** line
    /// — a soft-wrapped line counts, as in a browser — over the same layout
    /// ArrowUp/ArrowDown use ([`Self::input_text_layout`]); with `whole` to the
    /// start or end of the whole value. Which keys mean which is the
    /// platform's text keymap ([`text_key_action`], #951): Home/End and
    /// Ctrl+Home/End on Windows and Linux; Cmd+Left/Right and Cmd+Up/Down, or
    /// Shift+Home/End, on macOS. Shift moves the head and
    /// keeps the anchor. Without it a selection collapses and moves from its
    /// **head** — not its start or end, as the vertical arrows do: that is what
    /// Chrome 153 does, measured.
    ///
    /// Moving the caret drops the vertical goal (#307): the sync bumps
    /// [`Self::input_caret_generation`]. A Home or End that moves nothing does
    /// not sync, and so keeps the goal — Chrome's behaviour too, measured.
    ///
    /// A single-line `<input>` keeps the [`EditCommand`] path, whose
    /// `StringDocument` has one line: Home/End go to the ends of the value.
    fn handle_line_edge(&mut self, end: bool, shift: bool, whole: bool) {
        if self.live_focused_input_handler().is_none() {
            return;
        }
        let Some(node_id) = self.focused_input_node_id else {
            return;
        };
        let Some(doc) = self.doc.clone() else { return };
        let is_textarea = doc.borrow().tree.get(node_id).and_then(|n| n.tag()) == Some("textarea");
        if !is_textarea {
            self.handle_input_edit_command(match (end, shift, whole) {
                (false, false, false) => EditCommand::MoveToLineStart,
                (false, true, false) => EditCommand::SelectToLineStart,
                (true, false, false) => EditCommand::MoveToLineEnd,
                (true, true, false) => EditCommand::SelectToLineEnd,
                (false, false, true) => EditCommand::MoveToDocStart,
                (false, true, true) => EditCommand::SelectToDocStart,
                (true, false, true) => EditCommand::MoveToDocEnd,
                (true, true, true) => EditCommand::SelectToDocEnd,
            });
            return;
        }
        // Move within what the field displays (issue #238).
        self.adopt_focused_input_value_from_dom();
        let Some(state) = self.focused_input_state.as_ref() else {
            return;
        };
        let selection = state.selection.clone();
        let len = state.document.text_length();
        let text_edge = if end { len } else { 0 };
        let head_affinity = self.focused_input_caret_affinity(node_id);
        let (target, affinity) = if whole {
            (text_edge, rinch_core::dom::CaretAffinity::Downstream)
        } else {
            let d = doc.borrow();
            Self::input_text_layout(
                &d.tree,
                &mut self.hit_test_font_cx,
                &mut self.hit_test_layout_cx,
                node_id,
            )
            .and_then(|it| Self::visual_line_edge(&it.layout, selection.head.0, head_affinity, end))
            // An empty value: nothing to lay out, and both ends are 0.
            .unwrap_or((text_edge, rinch_core::dom::CaretAffinity::Downstream))
        };
        let target = target.min(len);
        let moved = if shift {
            Selection::new(selection.anchor, target)
        } else {
            Selection::cursor(target)
        };
        if moved == selection {
            return;
        }
        let Some(state) = self.focused_input_state.as_mut() else {
            return;
        };
        state.selection = moved;
        self.pending_input_caret_affinity.set(affinity);
        self.sync_input_cursor_to_dom();
    }
    fn handle_select_all(&mut self) {
        // With no field focused, all the read-only text a selection is in.
        if self.live_focused_input_handler().is_none() && self.select_all_text() {
            return;
        }
        self.handle_input_edit_command(EditCommand::SelectAll);
    }

    /// Select the word around the focused field's caret — the platform
    /// convention for a long press on Android (issue #813) — and say whether
    /// there was one. A caret on whitespace or punctuation, or in an empty
    /// field, selects nothing and stays where the press put it, which is what
    /// leaves an empty field showing only Paste. A read-only field still
    /// selects: selecting is not a mutation. A selection that already exists
    /// is kept — the seam's caret rule keeps it for a press inside it, and a
    /// long press on a selection is a request to act on it, not to shrink it
    /// to one word.
    ///
    /// Not an `EditCommand`: `SelectWordLeft`/`SelectWordRight` extend from
    /// the caret in one direction, and a caret sitting at the *start* of a
    /// word would have `MoveWordLeft` walk into the previous word first.
    /// `word_around` is the boundary rule, on its own so it can be pinned.
    pub fn select_word_at_caret(&mut self) -> bool {
        if self.live_focused_input_handler().is_none() {
            return false;
        }
        self.adopt_focused_input_value_from_dom();
        let Some(state) = self.focused_input_state.as_mut() else {
            return false;
        };
        // A press inside an existing selection keeps it (the seam's caret
        // rule), and that selection is what the toolbar acts on.
        if state.selection.anchor != state.selection.head {
            return true;
        }
        let text = state.document.to_text();
        let Some((start, end)) = word_around(&text, state.selection.head.offset()) else {
            return false;
        };
        state.selection = Selection::new(start, end);
        self.sync_input_cursor_to_dom();
        true
    }
    fn handle_copy(&mut self) {
        // Check for read-only text selection first
        if self.text_selection.as_ref().is_some_and(|s| !s.is_empty()) {
            self.copy_text_selection();
            return;
        }
        self.handle_input_edit_command(EditCommand::Copy);
    }
    /// Paste the clipboard's text into the focused `<input>`/`<textarea>`.
    ///
    /// **Asynchronous** (issue #328), as the editor's paste has been since
    /// #149. Reading the clipboard is a request to another process; against a
    /// hung X11 selection owner arboard waits up to four seconds, and this
    /// read used to happen on the UI thread — no repaint, no input, for that
    /// long. Now the read runs on the clipboard worker and the insertion is
    /// [deferred work](Self::run_deferred_work) that runs with the app when it
    /// answers (`complete_input_paste`). Answers whether a read was
    /// started: the field is unchanged when this returns either way.
    ///
    /// A **read-only** field starts no read at all, as a read-only editor
    /// does: the insertion would be refused, and a read is not free to make
    /// and discard (a four-second worst case, a clipboard-access prompt on
    /// some platforms). Neither does a field whose handler has gone or that
    /// has become disabled.
    ///
    /// The chord, the built-in context menu's Paste and a shell's toolbar
    /// (`perform_text_edit`, Android's floating toolbar) all come here.
    pub(crate) fn handle_paste(&mut self) -> bool {
        #[cfg(feature = "clipboard")]
        {
            if self.live_focused_input_handler().is_none() || self.focused_input_is_readonly() {
                return false;
            }
            let Some(node_id) = self.focused_input_node_id else {
                return false;
            };
            let epoch = self.focus_epoch;
            let sender = self.app_work_sender();
            crate::clipboard::paste_text_async(move |result| {
                // Sent whatever the read answered, so the completion — not
                // this worker-side closure — is the one place that decides.
                let text = result.unwrap_or_default();
                sender.send(move |app: &mut RinchApp| {
                    app.complete_input_paste(node_id, epoch, text);
                });
            });
            true
        }
        #[cfg(not(feature = "clipboard"))]
        {
            false
        }
    }

    /// The completion of [`Self::handle_paste`], on the main thread, once the
    /// read answered.
    ///
    /// The browser's rule for where it lands: the field's **current**
    /// selection, if the field that asked still holds the keyboard in the
    /// same focus gesture (`focus_epoch`), and nowhere otherwise. Focus that
    /// moved while the read was in flight — to another field, away and back,
    /// or off the page's controls — drops the paste rather than aiming it at
    /// something the user never pasted into. Everything else is the ordinary
    /// edit path's: a field that became read-only refuses it, a disabled one
    /// loses the keyboard (#315), a value the app wrote meanwhile is adopted
    /// first (#238), and the paste plus its `oninput`'s rewrite is one undo
    /// step (#288).
    #[cfg(feature = "clipboard")]
    pub(crate) fn complete_input_paste(&mut self, node_id: u64, epoch: u64, text: String) {
        if text.is_empty()
            || self.focus_target != FocusTarget::Input(node_id)
            || self.focus_epoch != epoch
        {
            return;
        }
        self.handle_input_edit_command(EditCommand::Paste(text));
    }
    fn handle_cut(&mut self) {
        self.handle_input_edit_command(EditCommand::Cut);
    }
    // Refused while an IME composition is shown: the preedit sits at the
    // caret in the engine's text, and undo would move the text under it, so
    // the commit would land somewhere the user never composed.
    fn handle_undo(&mut self) {
        if self.focused_input_preedit.is_none() {
            self.handle_input_edit_command(EditCommand::Undo);
        }
    }
    fn handle_redo(&mut self) {
        if self.focused_input_preedit.is_none() {
            self.handle_input_edit_command(EditCommand::Redo);
        }
    }

    // ── Input cursor DOM sync ─────────────────────────────────────────

    /// Write cursor/selection attributes to the focused input's DOM node, and
    /// its text to `value`.
    ///
    /// Except for a **pristine** `<textarea>` (no `value` attribute — its
    /// dirty value flag is clear) whose text is still its children's: writing
    /// `value` there would set the flag, and a focus or a caret move is not an
    /// edit (#1186). Every edit and every composition sets the flag first
    /// ([`Self::mark_focused_input_edited`]), so the text compare here is a
    /// net rather than the mechanism: a pristine field whose engine text
    /// differs from its children gets `value` written, because paint would
    /// otherwise draw the children while the caret attributes index the
    /// engine text. No path is known to reach it; no fixture pins it.
    fn sync_input_cursor_to_dom(&self) {
        // Any caret/text change invalidates a vertical move's goal x (#307).
        self.input_caret_generation
            .set(self.input_caret_generation.get().wrapping_add(1));
        let affinity = self
            .pending_input_caret_affinity
            .replace(rinch_core::dom::CaretAffinity::Downstream);
        let Some(node_id) = self.focused_input_node_id else {
            return;
        };
        let Some(state) = &self.focused_input_state else {
            return;
        };
        let Some(doc) = &self.doc else { return };

        let mut d = doc.borrow_mut();
        let text = state.document.to_text();
        // Leave the field's `value` as it is when it already reads as the
        // engine text: a pristine textarea keeps showing its children
        // (#1186), and an `<input>` keeps the attribute as written while its
        // sanitized value is the text (`"a\nb"` reads `"ab"`, #1554) — the
        // first edit that changes the text writes it.
        let keeps_value = d.tree.nodes.get(node_id).is_some_and(|node| {
            (rinch_dom::form_control::is_pristine_textarea(node)
                || node.attributes().contains_key("value"))
                && rinch_dom::form_control::control_value(&d.tree.nodes, node_id).as_deref()
                    == Some(text.as_str())
        });
        if let Some(node) = d.tree.nodes.get_mut(node_id) {
            if !keeps_value {
                node.write_attribute("value", &text);
            }
            node.write_attribute("data-focused", "true");
            node.write_attribute("data-cursor-pos", &state.selection.head.0.to_string());
            node.write_attribute(
                "data-selection-start",
                &state.selection.anchor.0.to_string(),
            );
            // The caret's side of a soft wrap (#941): written for the move
            // that set it, removed by every other sync.
            if affinity == rinch_core::dom::CaretAffinity::Upstream {
                node.write_attribute(rinch_dom::form_control::CARET_AFFINITY_ATTR, "upstream");
            } else {
                node.erase_attribute(rinch_dom::form_control::CARET_AFFINITY_ATTR);
            }
            node.dirty.insert(rinch_dom::DirtyFlags::PAINT);
            d.tree.damage.paint_dirty_nodes.push(node_id);
        }
        d.tree.invalidation.dirty_nodes.insert(node_id);
        // A `dir=auto` field takes its direction from the value (#2272).
        if !keeps_value {
            d.note_field_value_changed(node_id);
        }
        // A field scrolls its caret into view at the move that put it there
        // — an `<input>` horizontally (#1721), a `<textarea>` vertically
        // (#827) — so a run of keys between two frames scrolls as they would
        // one frame apart. Paint and the hit-test builders read the same
        // offset afterwards.
        let d = &mut *d;
        rinch_dom::form_control::reveal_caret(
            &mut d.tree,
            &mut d.font_cx,
            &mut d.layout_cx,
            node_id,
        );
    }

    /// Set the focused field's dirty value flag: write its text to `value`,
    /// for an edit that left the text as it was (retyping a selected
    /// character over itself), which [`Self::sync_input_cursor_to_dom`] cannot
    /// tell from no edit. Chrome sets the flag for it (#1186).
    fn mark_focused_input_edited(&self) {
        let (Some(node_id), Some(state), Some(doc)) = (
            self.focused_input_node_id,
            self.focused_input_state.as_ref(),
            self.doc.as_ref(),
        ) else {
            return;
        };
        let mut d = doc.borrow_mut();
        if let Some(node) = d.tree.nodes.get_mut(node_id)
            && !node.attributes().contains_key("value")
        {
            node.write_attribute("value", &state.document.to_text());
            d.note_field_value_changed(node_id);
        }
    }

    /// Clear focus-related attributes from the previously focused input node.
    fn clear_input_focus_attrs(&self) {
        let Some(node_id) = self.focused_input_node_id else {
            return;
        };
        let Some(doc) = &self.doc else { return };

        let mut d = doc.borrow_mut();
        // The selection stays with the control when it loses the keyboard, as
        // a browser's `selectionStart`/`selectionEnd` do: remember it for
        // `NodeHandle::selection_range` (issue #1678). Read from the bytes the
        // last sync wrote, which are what the field showed.
        let kept =
            rinch_core::dom::DomFocus::text_selection_range(&*d, rinch_core::dom::NodeId(node_id));
        if let Some(kept) = kept {
            d.tree.interaction.text_selections.insert(node_id, kept);
        }
        if let Some(node) = d.tree.nodes.get_mut(node_id) {
            node.erase_attribute("data-focused");
            node.erase_attribute("data-cursor-pos");
            node.erase_attribute("data-selection-start");
            node.erase_attribute(rinch_dom::form_control::CARET_AFFINITY_ATTR);
            node.erase_attribute("data-preedit");
            // A blur scrolls a single-line field back to its start (Chrome
            // 155), and the next focus starts from there (#1721).
            node.input_scroll_x.set(f32::NAN);
        }
        // The blurred field's caret and selection highlight go with these
        // attributes, and paint reads them straight off the node: name it, or
        // a partial frame leaves the caret drawn.
        d.tree.mark_paint_dirty(node_id);
    }

    // ── Tab navigation ─────────────────────────────────────────────────

    /// Handle Tab/Shift+Tab key to navigate between focusable elements.
    ///
    /// Answers whether Tab was used (`RinchApp::key_down_unused`, #3062): it
    /// moved the focus, or an open `trap_focus` overlay kept it. With no trap
    /// and nothing focusable in the document, Tab is unused.
    fn handle_tab(&mut self, shift: bool) -> bool {
        // Find current focused element: a focused input, a generic focusable
        // node held by the arbiter, or — falling back — the DOM's focused node
        // resolved upward to its nearest focusable ancestor (a pointer click
        // focuses the deepest hit element, so a click inside a focusable node
        // must still anchor Tab there).
        let current = match self.focus_target {
            // The arbiter is the source of truth; `focused_input_node_id` only
            // ever accompanies `Input` (kept as a fallback so a broken
            // invariant degrades to the same answer rather than anchoring Tab
            // on a stale input).
            FocusTarget::Input(id) | FocusTarget::Node(id) => Some(id),
            // A read-only editor lets Tab go (#833): it starts from the
            // editor's container, a stop only if the app gave it a `tabindex`
            // and otherwise placed in tree order like any non-stop start.
            #[cfg(feature = "windowing")]
            FocusTarget::Editor(id) => Some(id),
            _ => self.focused_input_node_id,
        };

        // `trap_focus` (issue #474): an open overlay confines Tab to itself, by
        // being the root the collection walks from. `handle_tab` wraps modulo
        // the list it is handed and knows nothing else, so containment costs
        // one substitution here and no change to the cycling below. Resolved
        // *after* `current`, because the trap chosen is the one the current
        // claim sits inside.
        // The node Tab starts from when it is not itself a Tab stop (a clicked
        // `tabindex="-1"` node): the arbiter's claim, else the DOM's focus.
        let probe = current.or_else(|| {
            let d = self.doc.as_ref()?.borrow();
            d.tree.interaction.focused_node
        });
        let trap = self.tab_trap_root(current);
        let TabStops { stops, probe_rank } = self.collect_tab_stops_from(trap.unwrap_or(0), probe);
        // A trap with nothing focusable inside it swallows Tab rather than
        // letting it out: that is what containment means, and it is the state a
        // browser leaves an `inert`-ed page in too.
        if stops.is_empty() {
            return trap.is_some();
        }
        // The sequence (issue #435): positive `tabindex` ascending, then `0`,
        // ties in tree order — a stable sort of the tree-ordered stops. The
        // focusable set stays tree-ordered in `stops`, because a start that is
        // not in the sequence resumes at its *tree* neighbour below.
        let sequence = Self::tab_sequence(&stops);
        let seq_pos = |node: u64| sequence.iter().position(|&n| n == node);

        let current_idx = current.and_then(seq_pos).or_else(|| {
            // A start the walk visited is not a stop, and resumes at its tree
            // neighbour below — also when it sits *inside* a stop, where Chrome
            // does not anchor on the enclosing stop (`D[2]{F[-1]} A E[2]`: Tab
            // from F is A, not E). The ancestor walk is for a claim the walk
            // could not place at all.
            if probe_rank.is_some() {
                return None;
            }
            let doc = self.doc.as_ref()?;
            let d = doc.borrow();
            let mut cur = d.tree.interaction.focused_node;
            while let Some(id) = cur {
                if let Some(idx) = seq_pos(id) {
                    return Some(idx);
                }
                cur = d.tree.get(id).and_then(|n| n.parent);
            }
            None
        });

        let n = sequence.len();
        let target_idx = match (current_idx, shift) {
            (Some(idx), false) => (idx + 1) % n,
            (Some(idx), true) => idx.checked_sub(1).unwrap_or(n - 1),
            // A start inside `root` that is not a Tab stop goes to the next
            // stop after it in TREE order, whatever that stop's tabindex, and
            // Shift+Tab to the previous one; the sequence continues from there.
            // With nothing after it, Tab goes to the first stop at `0` (not the
            // sequence's first) and Shift+Tab with nothing before it wraps to
            // the last — all as measured in Chrome 153 (`tab_order_tests`).
            (None, false) => match probe_rank {
                Some(r) if r < stops.len() => seq_pos(stops[r].0).unwrap_or(0),
                Some(_) => sequence
                    .iter()
                    .position(|&id| stops.iter().any(|&(s, t)| s == id && t <= 0))
                    .unwrap_or(0),
                None => 0,
            },
            (None, true) => match probe_rank {
                Some(r) if r > 0 => seq_pos(stops[r - 1].0).unwrap_or(n - 1),
                _ => n - 1,
            },
        };

        let target = sequence[target_idx];
        self.focus_element(target);
        // A Tab onto a text field or an editor is the user's interaction
        // (#2862).
        if self.focus_target == FocusTarget::Input(target) {
            self.spell_user_focus(target);
        }
        #[cfg(feature = "windowing")]
        if self.focus_target == FocusTarget::Editor(target)
            && let Some(handle) = crate::editor::editor_for_doc(self.doc_key(), target)
        {
            handle.spell_user_focus();
        }
        true
    }

    /// The Tab sequence over tree-ordered `stops` (issue #435): every positive
    /// `tabindex` in ascending order, then every `0`, ties in tree order — the
    /// HTML sequential focus navigation order. A stable sort, so tree order is
    /// what breaks ties.
    fn tab_sequence(stops: &[(u64, i32)]) -> Vec<u64> {
        let mut seq: Vec<(u64, i32)> = stops.to_vec();
        seq.sort_by_key(|&(_, t)| if t > 0 { (0u8, t) } else { (1u8, 0) });
        seq.into_iter().map(|(id, _)| id).collect()
    }

    /// Whether a node is disabled, and so takes no focus and accepts no edit —
    /// not by Tab, not by a mousedown claim, not from the keyboard.
    ///
    /// **Both spellings count.** `data-disabled` is what the runtime's own
    /// widgets write (`select_widget.rs`, for a disabled `<option>`); plain
    /// `disabled` is what the whole component library writes — `Button`,
    /// `ActionIcon`, `CloseButton`, `TextInput`, `Textarea`, `NumberInput`,
    /// `PasswordInput`, `Checkbox`, `Radio`, `Switch`, `NavLink`, `Pagination`,
    /// `Tabs`, `Accordion`, `DropdownMenu`, `Select`, `Fieldset`. Consulting only the
    /// first left every one of those tabbable, and a disabled `<input>` fully
    /// typable, which is issue #315.
    ///
    /// Both are **boolean attributes** — present means disabled whatever the
    /// value — but by two rules, because they answer to two authorities
    /// (issue #612). HTML `disabled` is read by **presence alone**, the way a
    /// browser reads it: `disabled="false"` disables, measured. rinch's own
    /// `data-disabled` keeps rinch's documented `"false"` escape, which the web
    /// backend implements for its sibling `data-nofocus` too. The probe this
    /// rule replaced demanded the literal `"true"`, which no in-tree writer
    /// produces.
    ///
    /// The rule itself lives in `rinch-dom` ([`rinch_dom::node_is_disabled`]),
    /// below both of its consumers: this focus machinery and CSS
    /// `:disabled`/`:enabled` matching (issue #429). Two hand-rolled copies is
    /// how a control comes to refuse input while still *styling* itself as
    /// enabled. Note CSS is deliberately **narrower** — it applies this rule
    /// only to the elements HTML lets be disabled, while focus applies it to
    /// any node, since rinch lets any `tabindex` node opt out of the Tab
    /// order.
    pub(crate) fn node_is_disabled(node: &rinch_dom::Node) -> bool {
        rinch_dom::node_is_disabled(node)
    }

    /// Whether a node is **read-only**: it focuses, selects and copies like any
    /// other field, but refuses every command that would change its text.
    ///
    /// A weaker thing than [`Self::node_is_disabled`], and the distinction is
    /// the point — `ColorInput` in a non-free-form format is the one in-tree
    /// writer, and it wants the field reachable and copyable while the swatch
    /// owns the value.
    ///
    /// An HTML boolean attribute, so **presence alone**, like `disabled` and
    /// like a browser: `<input readonly="false">` answers `.readOnly === true`
    /// and matches `:read-only` in Chrome 150 (issue #612). To say *writable*,
    /// remove the attribute — which is what a falsey reactive binding does
    /// (`NodeHandle::write_attribute`, #551).
    ///
    /// The `:read-only` half of that is the **oracle, not a description of
    /// desktop**: rinch supports ten pseudo-classes and `:read-only` is not among
    /// them (`rinch_dom::stylesheet::selector_impl`), so this predicate has no CSS
    /// consumer the way `node_is_disabled` has `:disabled`. It is quoted because it
    /// is how a browser answers the markup, which is what #612 aligned to.
    ///
    /// Tag-agnostic, like the rest of the focus machinery: a `<textarea>` is
    /// read-only by the same rule (pinned by
    /// `disabled_input_tests::readonly_false_on_a_textarea_refuses_text_and_is_inert_on_a_select`),
    /// while a `<select>` never reaches this predicate at all — it takes
    /// `FocusTarget::Node`, never `focused_input_node_id`.
    pub(crate) fn node_is_readonly(node: &rinch_dom::Node) -> bool {
        node.attributes().contains_key("readonly")
    }

    /// [`Self::node_is_disabled`] for the node itself, **or** an enclosing
    /// `<fieldset disabled>`.
    ///
    /// `<fieldset>` is the one element whose `disabled` reaches past itself:
    /// HTML disables every descendant control, which is the whole reason the
    /// element exists. The exception HTML also carves — controls inside the
    /// fieldset's **first `<legend>`** stay enabled, so a form can put its own
    /// "enable this section" checkbox there — is honoured too.
    ///
    /// Everything else disables only itself (a disabled `<button>` does not
    /// disable a `<span>` inside it), which is why the Tab collector's own
    /// comment about not skipping subtrees still stands for every other tag.
    pub(crate) fn node_is_disabled_in_tree(tree: &rinch_dom::NodeTree, node_id: u64) -> bool {
        rinch_dom::node_is_disabled_in_tree(tree, node_id)
    }

    /// A node's `tabindex` as an integer, if it carries a parseable one.
    ///
    /// The single spelling of "does this node opt into focus", shared by the
    /// Tab collector, the mousedown claim, the programmatic-focus path and the
    /// arbiter's liveness probe — they must agree, and four hand-rolled copies
    /// of `get("tabindex").and_then(parse)` could not be relied on to.
    ///
    /// Read by HTML's rules for parsing integers (#1138), as a browser reads
    /// it: `" 3"`, `"2.5"` and `"3abc"` are 3, 2 and 3, and a value past `i32`
    /// is not a `tabindex` at all. `i32::from_str` rejected the first three.
    pub(crate) fn node_tabindex(node: &rinch_dom::Node) -> Option<i32> {
        node.attributes()
            .get("tabindex")
            .and_then(rinch_core::dom::parse_html_integer)
    }

    /// The `tabindex` a node **behaves as** — explicit, or implied by its tag
    /// (issue #252).
    ///
    /// An explicit parseable `tabindex` always wins. That is the browser rule,
    /// and it is what keeps the `tabindex="-1"` opt-outs on `NumberInput`'s and
    /// `PasswordInput`'s stepper buttons working unchanged now that a
    /// `<button>` is focusable by tag.
    ///
    /// Otherwise the **implicitly focusable** tags answer `0`: `<button>`,
    /// `<select>`, `<textarea>`, `<input>`, and `<a>` **with a non-empty
    /// `href`** (a bare `<a>` is not a link and is not focusable, in a browser
    /// either). Before this, the desktop Tab order was text fields and `Tree`
    /// nodes and *nothing else* — `Button`, `ActionIcon`, `CloseButton`, `Tab`,
    /// `AccordionControl`, `Pagination`, `DropdownMenuItem`, `NavLink`, every
    /// Modal/Drawer/Alert/Notification closer and the `BorderlessWindow`
    /// controls were all unreachable by keyboard, while the same components are
    /// ordinary Tab stops on `rinch-web`.
    ///
    /// `<summary>` is deliberately **not** in the set: rinch has no `<details>`
    /// disclosure behaviour, so a focusable `<summary>` would be a Tab stop
    /// that does nothing.
    pub(crate) fn effective_tabindex(node: &rinch_dom::Node) -> Option<i32> {
        if let Some(explicit) = Self::node_tabindex(node) {
            return Some(explicit);
        }
        Self::tag_is_focusable(node).then_some(0)
    }

    /// Whether this node's **tag** makes it focusable without a `tabindex`.
    fn tag_is_focusable(node: &rinch_dom::Node) -> bool {
        match node.tag() {
            Some("button" | "select" | "textarea" | "input") => true,
            // A link is focusable because it navigates; one with no href does
            // not, and a browser does not focus it either.
            Some("a") => node
                .attributes()
                .get("href")
                .is_some_and(|h| !h.trim().is_empty()),
            _ => false,
        }
    }

    /// Whether focusing this node hands it to the **text engine**
    /// (`FocusTarget::Input`, an `EditableState` over its `value`) rather than
    /// taking it as a generic focusable node.
    ///
    /// `<select>` is excluded whatever handlers it carries, and that is issue
    /// #424: a `<select>` with a change handler writes `data-oninput` like any
    /// other control an app listens to, and branching on that attribute alone
    /// installed an `EditableState` over the select's `value`. Tab onto it
    /// turned it into a typable text field whose keystrokes rewrote `value` and
    /// fired `oninput`. Widening the Tab order (#252) admits every `<select>`,
    /// so the tag has to be tested first or the bug multiplies.
    ///
    /// Two things make a node a text field. Its **element**
    /// ([`Self::node_is_text_entry`]): every text-entry `<input>` and every
    /// `<textarea>`, whether or not the app listens to it, as in a browser —
    /// an uncontrolled field is read later with `live_value()` (issue #2585;
    /// before it, a bare `input { }` was neither focusable as a field nor
    /// editable on desktop). And **`data-oninput`**, for a custom control an
    /// app drives itself, which has no tag of its own. A
    /// `<input type="checkbox">` inside a `Checkbox` is neither (the handler
    /// is on the `<label>`), so it takes generic node focus and Space walks up
    /// to the label's `data-rid`, which is the pattern working as designed.
    pub(crate) fn node_takes_text_focus(node: &rinch_dom::Node) -> bool {
        node.tag() != Some("select")
            && (node.attributes().contains_key("data-oninput") || Self::node_is_text_entry(node))
    }

    /// Whether `node` is a text control by its element alone: a `<textarea>`,
    /// or an `<input>` whose type takes typed text — absent, unknown and
    /// every text type alike ([`crate::menu::input_type_takes_text`]), never
    /// `checkbox`, `radio`, `range`, `color`, `file`, `hidden`, `image` or the
    /// three buttons (issue #2585).
    pub(crate) fn node_is_text_entry(node: &rinch_dom::Node) -> bool {
        match node.tag() {
            Some("textarea") => true,
            Some("input") => node
                .attributes()
                .get("type")
                .is_none_or(crate::menu::input_type_takes_text),
            _ => false,
        }
    }

    /// The `oninput` handler a text field focused on `node` dispatches to:
    /// `Some(Some(id))` for a `data-oninput` control, `Some(None)` for a text
    /// control the app does not listen to ([`Self::node_is_text_entry`],
    /// issue #2585), and `None` when the node is no text field or its
    /// `data-oninput` is malformed — which takes no input claim, as before.
    pub(crate) fn text_field_handler(node: &rinch_dom::Node) -> Option<Option<usize>> {
        match node.attributes().get("data-oninput") {
            Some(s) => s.parse::<usize>().ok().map(Some),
            None => Self::node_is_text_entry(node).then_some(None),
        }
    }

    /// What a pointer press on `hit` does to the keyboard claim.
    ///
    /// The **one** answer to "what does this press focus?" — the mousedown
    /// claim asks it, and so does `handle_click`'s decision about whether to
    /// release the claim. Those two used to disagree (issue #316, item 3): the
    /// release check accepted *any* ancestor, so a press on a nested focusable
    /// — or on an `<input>` — inside the focused node counted as "still inside
    /// it" and the outer node kept the keyboard while the user interacted with
    /// something else.
    ///
    /// The walk runs from the hit node upwards and answers with the first rule
    /// that matches:
    ///
    /// 1. **`data-nofocus`** anywhere on the chain ⇒ [`PressFocus::Preserve`].
    ///    Whatever holds the keyboard keeps it, and the click still fires — the
    ///    `preventDefault()`-on-mousedown mechanism browsers converged on, which
    ///    desktop had no equivalent of (issue #312). It is checked *before* the
    ///    focusable test on the same node, so a `tabindex` toolbar button can
    ///    carry it, and it is checked all the way to the root, so a whole
    ///    toolbar can carry it once instead of every button in it.
    /// 2. **`data-oninput`** ⇒ [`PressFocus::Release`]. An `<input>` inside a
    ///    focusable wrapper belongs to the text engine, which claims it on the
    ///    click path; announcing a gain-then-loss on the wrapper for a press
    ///    that was never the wrapper's would be wrong. Because this is reached
    ///    before rule 1 can see an ancestor, a text field *inside* a
    ///    `data-nofocus` region still focuses normally — a link-URL field in an
    ///    editor toolbar is usable.
    /// 3. **A parseable `tabindex` on an enabled node** ⇒
    ///    [`PressFocus::Node`], the nearest focusable ancestor-or-self, exactly
    ///    as a browser resolves a mousedown's focus target (issue #147,
    ///    decision 2). `-1` counts: it is click-focusable though not tabbable,
    ///    so a click-focused custom control has live Enter/Space and `on_key`
    ///    immediately rather than only after being reached by Tab. The walk
    ///    keeps going after this, to give rule 1 its chance at an ancestor.
    ///
    /// Nothing matched ⇒ [`PressFocus::Release`].
    pub(crate) fn resolve_click_focus(tree: &rinch_dom::NodeTree, hit: Option<u64>) -> PressFocus {
        let mut cur = hit;
        let mut focusable = None;
        while let Some(nid) = cur {
            let Some(node) = tree.get(nid) else { break };
            if Self::node_is_nofocus(node) {
                return PressFocus::Preserve;
            }
            // A control with its own focus machinery is not a generic
            // focusable: the text engine claims `<input>`/`<textarea>` (and
            // any `data-oninput` node) on the click path, and a `<select>` is
            // claimed by its popup. Taking `FocusTarget::Node` first would
            // announce a gain-then-loss on it (issue #314).
            if node.attributes().contains_key("data-oninput")
                || matches!(node.tag(), Some("input" | "textarea" | "select"))
            {
                return PressFocus::Release;
            }
            // `node_is_disabled_in_tree`, **not** `node_is_disabled`: a control
            // inside a `<fieldset disabled>` takes no claim from a press either
            // (issue #315). Load-bearing, and easy to lose — the inline walk this
            // function replaced (before #316 item 3 collapsed the two walks into
            // one) asked the fieldset-aware question, and #312's `PressFocus`
            // rewrite reintroduced the self-only one, so this merge had to choose
            // deliberately: taking the self-only predicate deletes the guarantee
            // while compiling and passing everything else. Pinned by
            // `a_press_on_a_focusable_inside_a_disabled_fieldset_claims_nothing`,
            // which is the only test that separates the two predicates: a disabled
            // `<fieldset>` is the one shape where they disagree.
            if focusable.is_none()
                && !Self::node_is_disabled_in_tree(tree, nid)
                && Self::effective_tabindex(node).is_some()
            {
                focusable = Some(nid);
            }
            cur = node.parent;
        }
        match focusable {
            Some(nid) => PressFocus::Node(nid),
            None => PressFocus::Release,
        }
    }

    /// Whether a node declines to take focus from a pointer press
    /// (`data-nofocus`, issue #312).
    ///
    /// One of rinch's **own** boolean attributes, so it keeps rinch's `"false"`
    /// escape: present means on whatever the value, and only the explicit
    /// `"false"` opts out. `rinch-web` implements the same escape deliberately
    /// (`[data-nofocus]:not([data-nofocus="false" i])`), which is why this is a
    /// convention rather than the desktop quirk the HTML attributes' escape was
    /// (issue #612). The rule is [`rinch_core::dom::data_attr_is_on`], shared
    /// with `data-disabled`'s reader.
    pub(crate) fn node_is_nofocus(node: &rinch_dom::Node) -> bool {
        node.attributes()
            .get("data-nofocus")
            .is_some_and(rinch_core::dom::data_attr_is_on)
    }

    /// Whether a node declares itself a **focus trap** (`data-trap-focus`,
    /// issue #474).
    ///
    /// rinch's third own boolean attribute, so it keeps rinch's `"false"`
    /// escape exactly as `data-nofocus` does, through the one shared rule
    /// [`rinch_core::dom::data_attr_is_on`]. `rinch-web` implements the same
    /// escape (`[data-trap-focus]:not([data-trap-focus="false" i])`), which is
    /// what makes it a convention rather than a desktop quirk.
    ///
    /// Presence is what an overlay writes and *absence* is what it writes when
    /// it closes — `NodeHandle::write_attribute` removes it for a falsey value,
    /// which is why the attribute is in
    /// [`rinch_core::dom::is_boolean_attribute`]. A closed overlay that left
    /// `data-trap-focus="false"` behind would still be skipped by this reader,
    /// but only by the escape; the removal is the guarantee, and the escape is
    /// the backstop.
    pub(crate) fn node_traps_focus(node: &rinch_dom::Node) -> bool {
        node.attributes()
            .get("data-trap-focus")
            .is_some_and(rinch_core::dom::data_attr_is_on)
    }

    /// Whether a node has a box the user could reach — a non-zero layout (or,
    /// for a flowed inline element, a place in an inline formatting context),
    /// and not `visibility: hidden`/`collapse`.
    ///
    /// Shared by the focusable collector and the trap-root search so the two
    /// cannot drift: a closed `Modal`'s root is `display: none`, which is a zero
    /// box, and a trap the collector would find nothing inside must not be
    /// chosen as the root in the first place — that would leave Tab dead for
    /// the rest of the session.
    ///
    /// **A flowed inline element** (`<a href>` in a paragraph, a
    /// `<span tabindex="0">`) owns no Taffy box: its `layout` is a `0x0` ghost
    /// while its text is painted (issue #2963). It is rendered when it is
    /// content of an inline formatting context —
    /// [`rinch_dom::Node::is_flowed_inline_element`], whose `ifc_root` every
    /// IFC pass recomputes, and which an element under a `display: none`
    /// ancestor (inline or block) does not keep. Its width does not matter:
    /// Chrome 158 stops Tab on an empty `<a href></a>`, whose rect is `0x17`.
    fn node_is_visible(node: &rinch_dom::Node) -> bool {
        if matches!(
            node.computed_style.visibility,
            rinch_dom::computed_style::VisibilityValue::Hidden
                | rinch_dom::computed_style::VisibilityValue::Collapse
        ) {
            return false;
        }
        node.is_flowed_inline_element() || (node.layout.width > 0.0 && node.layout.height > 0.0)
    }

    /// The live focus trap Tab is confined to, if any (issue #474).
    ///
    /// Two rules, in order:
    ///
    /// 1. **The nearest visible trap the current claim sits inside.** Whatever
    ///    holds the keyboard keeps it.
    /// 2. **Otherwise, the last visible trap in DOM pre-order.** Nothing is
    ///    focused, or focus is outside every trap (an overlay that has just
    ///    opened, before anything inside it is focused). Last, not first, is
    ///    the nesting rule: an overlay opened from inside another is rendered
    ///    deeper, so later.
    ///
    /// **The two rules agree about nesting, and that is worth knowing before
    /// touching either.** For a trap inside a trap the inner one is *both* the
    /// nearest ancestor of a claim inside it and the last in pre-order, so rule
    /// 2 alone answers "the inner wins while it is open" and "the outer takes
    /// over when it closes" — measured, by deleting rule 1 and watching the
    /// nesting fixtures stay green. Rule 1 earns its place on **siblings**:
    /// two traps open at once where neither contains the other (a `Drawer` and
    /// a `Popover` elsewhere on the page), where rule 2 would drag Tab out of
    /// the one the user is typing in and into the later one.
    /// `trap_focus_tests::focus_inside_one_of_two_sibling_traps_stays_in_that_one`
    /// is the sole witness; delete it and rule 1 has no test at all.
    ///
    /// **`z-index` is deliberately not consulted**, so a raised-but-earlier
    /// overlay loses to a later one. That matches the Escape dismiss stack,
    /// which is LIFO by registration for the same reason, and it means one
    /// mental model covers both keys.
    ///
    /// Visibility is checked at every step, so a *closed* overlay is skipped
    /// even if it kept the attribute — see [`Self::node_is_visible`].
    fn tab_trap_root(&self, current: Option<u64>) -> Option<u64> {
        let doc = self.doc.as_ref()?;
        let d = doc.borrow();

        // 1. Ancestor-or-self of whatever holds focus. The DOM's own focused
        //    node is the fallback for a claim the arbiter does not model as a
        //    node id (a `Select` popup, the editor).
        let mut cur = current.or(d.tree.interaction.focused_node);
        while let Some(id) = cur {
            let Some(node) = d.tree.get(id) else { break };
            if Self::node_traps_focus(node) && Self::node_is_visible(node) {
                return Some(id);
            }
            cur = node.parent;
        }

        // 2. The last one in pre-order. The walk pushes children in reverse so
        //    the stack pops them in document order, which is what makes "last"
        //    mean last in the document rather than last visited.
        let mut last = None;
        let mut stack = vec![0u64];
        while let Some(nid) = stack.pop() {
            let Some(node) = d.tree.get(nid) else {
                continue;
            };
            if Self::node_traps_focus(node) && Self::node_is_visible(node) {
                last = Some(nid);
            }
            for &child in node.children.iter().rev() {
                stack.push(child);
            }
        }
        last
    }

    /// Whether the subtree at `root` starts out disabled by an ancestor
    /// `<fieldset disabled>` above it.
    ///
    /// [`Self::collect_focusable_nodes_from`] inherits the flag downwards, so a
    /// walk that starts below the root of the document has to be told what it
    /// would have inherited on the way down. Walking up instead of down gives
    /// the same answer, including HTML's carve-out: only the fieldset's *own*
    /// first `<legend>` is exempt from it, and an outer disabled fieldset still
    /// reaches into a nested legend.
    fn inherited_disable_above(d: &RinchDocument, root: u64) -> bool {
        let mut child = root;
        let mut cur = d.tree.get(root).and_then(|n| n.parent);
        while let Some(id) = cur {
            let Some(node) = d.tree.get(id) else { break };
            if Self::node_is_disabled(node)
                && node.tag() == Some("fieldset")
                && rinch_dom::first_legend_child(&d.tree, node) != Some(child)
            {
                return true;
            }
            child = id;
            cur = node.parent;
        }
        false
    }

    /// Collect all focusable node IDs in DOM pre-order.
    ///
    /// **Tree order, not Tab order** — `handle_tab` sorts positive `tabindex`
    /// first itself ([`Self::tab_sequence`], issue #435). Tests only: the
    /// runtime walks through [`Self::collect_tab_stops_from`].
    #[cfg(test)]
    fn collect_focusable_nodes(&self) -> Vec<u64> {
        self.collect_focusable_nodes_from(0)
    }

    /// The same collection, confined to the subtree at `root`, in tree order.
    ///
    /// `root = 0` is the whole document, which is what
    /// `Self::collect_focusable_nodes` asks for. Any other root is a focus
    /// trap (issue #474) — and because `handle_tab` wraps modulo the list it is
    /// given, confining the list is the whole of confining Tab. Tree order is
    /// also what [`Self::focus_into_subtree`] needs: HTML picks a dialog's
    /// focus delegate in tree order, not in Tab order.
    fn collect_focusable_nodes_from(&self, root: u64) -> Vec<u64> {
        self.collect_tab_stops_from(root, None)
            .stops
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    }

    /// The walk behind [`Self::collect_focusable_nodes_from`]: every Tab stop
    /// under `root` in tree order with the `tabindex` it behaves as (`0` for a
    /// `data-oninput` control with none), plus — when `probe` is inside `root`
    /// — how many stops precede it in tree order, which is where a Tab from a
    /// node that is not itself a stop resumes.
    fn collect_tab_stops_from(&self, root: u64, probe: Option<u64>) -> TabStops {
        let Some(doc) = &self.doc else {
            return TabStops {
                stops: Vec::new(),
                probe_rank: None,
            };
        };
        let d = doc.borrow();
        let mut result = Vec::new();
        let mut out_probe_rank = None;

        // Walk DOM tree depth-first from `root`. The flag rides the stack
        // because `<fieldset disabled>` is the one element whose `disabled`
        // reaches its whole subtree, and inheriting it downwards costs nothing
        // where an ancestor walk per node would be quadratic. It is seeded from
        // *above* `root`, which is a no-op for the whole-document walk and the
        // only way a trap inside a disabled fieldset stays disabled.
        let mut stack: Vec<(u64, bool)> = vec![(root, Self::inherited_disable_above(&d, root))];
        while let Some((nid, inherited_disabled)) = stack.pop() {
            let Some(node) = d.tree.get(nid) else {
                continue;
            };
            if probe == Some(nid) {
                out_probe_rank = Some(result.len());
            }

            // A disabled or negative-tabindex node is not itself focusable, but
            // its children still are (web semantics remove only the node from
            // the Tab order, not its subtree — `<fieldset>` above is the sole
            // exception). Same for zero-size or `visibility: hidden`
            // (invisible, unclickable) nodes. The tabindex test parses like the
            // focusable test below so `-2`, `-01`, … are negative too, not just
            // the literal string "-1".
            let self_disabled = Self::node_is_disabled(node);
            let skip_self = self_disabled
                || inherited_disabled
                || Self::effective_tabindex(node).is_some_and(|v| v < 0)
                || !Self::node_is_visible(node);

            if !skip_self {
                // Focusable: an effective `tabindex >= 0` — explicit, or
                // implied by the tag (issue #252) — or a custom control that
                // takes text input without one.
                let has_oninput = node.attributes().contains_key("data-oninput");
                let tabindex = Self::effective_tabindex(node).filter(|&v| v >= 0);

                if has_oninput || tabindex.is_some() {
                    result.push((nid, tabindex.unwrap_or(0)));
                }
            }

            // A disabled `<fieldset>` disables its descendants — except those
            // inside its first `<legend>`, which HTML keeps enabled so a form
            // can put the control that re-enables the section there.
            let is_disabling_fieldset = self_disabled && node.tag() == Some("fieldset");
            let disables_subtree = inherited_disabled || is_disabling_fieldset;
            // Only *this* fieldset's legend is exempt from *this* fieldset. An
            // outer disabled fieldset still reaches in, so an already-inherited
            // disable is not undone by a nested legend.
            let legend_exempt = (is_disabling_fieldset && !inherited_disabled)
                .then(|| rinch_dom::first_legend_child(&d.tree, node))
                .flatten();

            // Push children in reverse order so first child is processed first
            for &child_id in node.children.iter().rev() {
                stack.push((
                    child_id,
                    disables_subtree && Some(child_id) != legend_exempt,
                ));
            }
        }

        TabStops {
            stops: result,
            probe_rank: out_probe_rank,
        }
    }

    /// Apply a parked `FocusRequest` (issue #695), **after a layout pass**.
    ///
    /// The one place the request kinds are turned into arbiter transitions, so
    /// every consumer that can promise a fresh layout behaves identically.
    /// Called with no outstanding borrow of `self.doc`: everything below can run
    /// user code through the arbiter's teardown.
    ///
    /// Consumers go through [`Self::drain_focus_requests`], which also says
    /// what a consumer that *cannot* promise a fresh layout does.
    pub(crate) fn apply_focus_request(&mut self, request: rinch_core::FocusRequest) {
        match request {
            rinch_core::FocusRequest::Node(node_id) => self.try_focus_input(node_id),
            rinch_core::FocusRequest::Into(root, policy) => self.focus_into_subtree(root, policy),
            rinch_core::FocusRequest::Restore { opener, root } => {
                self.apply_focus_restore(opener, root)
            }
        }
    }

    /// Drain and apply the focus work parked for this document — the parked
    /// [`FocusRequest`](rinch_core::FocusRequest) and every release
    /// (`EditorHandle::blur`, [`rinch_core::post_release_request`]) — one after
    /// another **in the order they were posted**, so a `focus()` and a
    /// `blur()` from the same handler or effect end the way the later one
    /// says. Returns whether anything was applied.
    ///
    /// `layout_is_fresh: false` is for the two synchronous drains that sit
    /// directly after `dispatch_event` and have **not** run a layout. A request
    /// that needs one is then left parked, not answered: resolving an `Into`
    /// against the pre-open tree finds every child still boxless, focuses
    /// nothing, and — because the slot has been emptied — the post-layout turn
    /// that follows finds nothing to do. The move is lost for good rather than
    /// delayed, which is what happened to every overlay opened by a **mouse
    /// click** (`click_handling`) or by **Enter/Space** (`activate_focused_node`),
    /// i.e. essentially all of them (issue #695). The releases posted around it
    /// wait with it, so the order holds. The `AboutToWait` arm runs every loop
    /// iteration, so parked work is always picked up.
    ///
    /// `Node` is applied at once either way: it is the pre-#695
    /// `request_focus`, whose target is a node the handler already has in hand,
    /// and deferring it would change behaviour that predates this.
    pub(crate) fn drain_focus_requests(&mut self, layout_is_fresh: bool) -> bool {
        let steps = rinch_core::take_pending_focus_steps(self.doc_key(), layout_is_fresh);
        let mut any = !steps.is_empty();
        for step in steps {
            match step {
                rinch_core::FocusStep::Request(request) => self.apply_focus_request(request),
                rinch_core::FocusStep::Release(node_id) => self.blur_node(node_id),
            }
        }
        // The mounted document's `autofocus` (#2731), after whatever the app
        // asked for: as in Chrome, it applies only while nothing is focused.
        if layout_is_fresh && std::mem::take(&mut self.autofocus_pending) {
            any |= self.apply_autofocus();
        }
        any
    }

    /// Focus the mounted document's first `autofocus` element in tree order
    /// (issue #2731), as Chrome does when a document loads — unless something
    /// already holds the focus (an app's own `focus()` made while building, or
    /// a click), which Chrome lets win too. Answers whether it focused one.
    ///
    /// The candidates are `focus_into_subtree`'s — `collect_focusable_nodes_from`
    /// over `<body>` — so a hidden or disabled `autofocus` element is passed
    /// over, and it needs the fresh layout its visibility filter reads: run
    /// only from a drain that has one.
    fn apply_autofocus(&mut self) -> bool {
        if self.focus_target != FocusTarget::None {
            return false;
        }
        let Some(body) = self.doc.as_ref().map(|d| d.borrow().body().0) else {
            return false;
        };
        self.focus_into_subtree(body, rinch_core::dom::FocusIntoPolicy::AutofocusOnly);
        self.focus_target != FocusTarget::None
    }

    /// Apply the focus work parked for this document before a key, a
    /// composition or the window's keyboard enter is handled (issue #2731),
    /// so the key reaches — and the app hears the window is focused with —
    /// the element a `focus()`, an overlay's `focus_into` or `autofocus` asked
    /// for. A request that needs a layout used to stay parked here until the
    /// turn's `AboutToWait`, and a key arriving first went nowhere; now the
    /// layout is run first, only when such a request (or the mount's
    /// `autofocus`) is waiting.
    pub(crate) fn drain_focus_before_input(&mut self, vp_w: f32, vp_h: f32) -> bool {
        if self.autofocus_pending || rinch_core::pending_focus_request_needs_layout(self.doc_key())
        {
            self.resolve_and_repaint(vp_w, vp_h);
            self.drain_focus_requests(true)
        } else {
            self.drain_focus_requests(false)
        }
    }

    /// Drain and apply every pending [`NodeHandle::set_selection_range`]/
    /// `select()` request (issue #552), at the same points
    /// [`Self::drain_focus_requests`] runs — including, when both were posted
    /// from the same effect (`focus()` then `set_selection_range()`, the "open a rename box,
    /// focused and with its name selected" shape), **after** that drain, so
    /// a request for a node this very turn just focused lands on the live
    /// `EditableState` rather than finding it not-yet-focused and being
    /// stashed.
    ///
    /// Drains **all** of them, not one: the channel is keyed per node (review
    /// of #1325, finding 2), so two different nodes' requests posted in the
    /// same tick — a form restoring two independent selections, with no
    /// `focus()` between them — must both land rather than the second
    /// silently discarding the first.
    ///
    /// Answers whether a request was applied to the focused field, which then
    /// shows a new selection: the caller asks for the frame (#2608 review — a
    /// wake no longer asks for one because a signal changed, and a second
    /// window drains these in its `AboutToWait`, after the wake decided).
    pub(crate) fn drain_pending_text_selection(&mut self) -> bool {
        let mut applied = false;
        for (node_id, start, end, direction) in
            rinch_core::take_pending_text_selection_requests(self.doc_key())
        {
            applied |= self.apply_or_stash_text_selection(node_id, start, end, direction);
        }
        self.prune_stale_text_selection_stash();
        applied
    }

    /// Apply a text-selection request (issue #552) to the focused input
    /// directly if `node_id` already holds the keyboard — converting the
    /// UTF-16 offsets to the byte offsets `EditableState` keeps, and
    /// resyncing the caret/selection overlay — or stash it in
    /// `pending_text_selection` for [`Self::try_focus_input`] to consult the
    /// next time `node_id` is focused. Mirrors a browser's own
    /// `setSelectionRange()`/`select()` on an unfocused control: the range is
    /// set immediately and simply shows up the first time the control is
    /// focused.
    ///
    /// **Only stashes for a node `node_takes_text_focus` would accept**
    /// (review of #1325, finding 3): a checkbox, a `<select>`, or a generic
    /// `FocusTarget::Node` never reaches `try_focus_input`'s stash-consuming
    /// branch at all, so stashing for one would sit forever, unconsumed — a
    /// silent, unbounded leak. A browser's own `setSelectionRange` throws
    /// `InvalidStateError` on such a control; dropping the request is rinch's
    /// equivalent (see `DomFocus::set_selection_range`'s doc comment).
    pub(crate) fn apply_or_stash_text_selection(
        &mut self,
        node_id: u64,
        start: usize,
        end: usize,
        direction: rinch_core::dom::SelectionDirection,
    ) -> bool {
        if self.focused_input_node_id == Some(node_id)
            && let Some(state) = self.focused_input_state.as_mut()
        {
            let text = state.document.to_text();
            let start_byte = utf16_units_to_byte_offset(&text, start);
            let end_byte = utf16_units_to_byte_offset(&text, end);
            state.selection = selection_for_range(direction, start_byte, end_byte);
            self.pending_text_selection.remove(&node_id);
            self.sync_input_cursor_to_dom();
            self.scene_dirty = true;
            return true;
        }
        let takes_text_focus = self.doc.as_ref().is_some_and(|doc| {
            doc.borrow()
                .tree
                .get(node_id)
                .is_some_and(Self::node_takes_text_focus)
        });
        if takes_text_focus {
            self.pending_text_selection
                .insert(node_id, (start, end, direction));
            // What `NodeHandle::selection_range` reads back for the control
            // until it is focused (issue #1678).
            if let Some(doc) = &self.doc {
                doc.borrow_mut()
                    .tree
                    .interaction
                    .text_selections
                    .insert(node_id, (start, end, direction));
            }
        }
        false
    }

    /// Drop any `pending_text_selection` entry whose node is no longer
    /// **connected** to the document (`DomTree::is_connected`) — review
    /// of #1325, finding 3 — so a node that is stashed and then removed
    /// before ever being focused does not hold its entry forever. Checked by
    /// connectivity rather than slab presence: `remove()`/`discard()` are
    /// both a detach on desktop today (#723 — `discard` does not actually
    /// free the slot), so a slab-presence check would never fire. Cheap and
    /// called on every drain (`pending_text_selection` holds only nodes a
    /// `set_selection_range` named and that have not yet been focused, which
    /// is small in practice).
    ///
    /// **Does not close the #304 recycled-slab-id hazard** CLAUDE.md
    /// documents for every node-keyed registry: a removed node's id can be
    /// handed to an unrelated new node before this prune next runs, and that
    /// node would then inherit the stale request. Accepted as a pre-existing,
    /// project-wide hazard class (shared with `active_element`,
    /// `register_focus_target`'s registry, …) rather than one this map
    /// introduces or could close alone.
    fn prune_stale_text_selection_stash(&mut self) {
        if self.pending_text_selection.is_empty() {
            return;
        }
        let Some(doc) = self.doc.clone() else {
            self.pending_text_selection.clear();
            return;
        };
        let d = doc.borrow();
        self.pending_text_selection.retain(|&node_id, _| {
            rinch_core::dom::DomTree::is_connected(&*d, rinch_core::dom::NodeId(node_id))
        });
    }

    /// Give the keyboard back now that the overlay rooted at `root` has closed,
    /// or let it go (issue #695) — the apply-time half of
    /// [`DomFocus::restore_focus`](rinch_core::dom::DomFocus::restore_focus),
    /// where the boxes are current.
    ///
    /// Three rules, in order, none of which the component that posted this could
    /// have applied itself:
    ///
    /// 1. **A claim outside `root` is the user's.** They moved the keyboard out
    ///    of the overlay before it closed, so nothing happens — HTML's dialog
    ///    rule, which returns focus only when the dialog contained it, or when
    ///    nothing did.
    /// 2. **Hand it back only if `opener` can take it now.** Attachment is not
    ///    enough: an opener that went `disabled` while the dialog worked, or one
    ///    that lives inside an *outer* overlay which has since closed, is
    ///    connected and unfocusable. `try_focus_input` silently refuses the
    ///    first and silently *accepts* the second — it has no visibility test —
    ///    so committing on attachment leaves the claim in a `display: none`
    ///    subtree either way. The focus is **verified** afterwards, as
    ///    `rinch-web` and `handle_trapped_tab` verify theirs, so a refusal the
    ///    predicate did not anticipate still falls through to rule 3.
    /// 3. **Otherwise release the claim**, which by rule 1 is inside `root`.
    fn apply_focus_restore(&mut self, opener: Option<u64>, root: u64) {
        let restorable = opener.filter(|&id| self.node_can_take_focus_now(id));
        let Some(claim) = self.claim_node_or_dom_focus() else {
            // Nothing holds the keyboard. Rule 1 counts that as the overlay's to
            // return — a browser restores from `<body>` too — so the hand-back
            // still runs and rule 3 has nothing to release.
            if let Some(id) = restorable {
                self.restore_onto(id);
            }
            return;
        };
        if !self.node_is_self_or_descendant(claim, root) {
            return;
        }
        if let Some(id) = restorable {
            self.restore_onto(id);
            if matches!(
                self.focus_target,
                FocusTarget::Input(cur) | FocusTarget::Node(cur) if cur == id
            ) {
                return;
            }
            #[cfg(feature = "windowing")]
            if self.focus_target == FocusTarget::Editor(id) {
                return;
            }
        }
        self.blur_node(claim);
    }

    /// Give `id` the keyboard for [`Self::apply_focus_restore`]: an editor's
    /// container through `try_focus_input`, which hands it to the editor as
    /// `EditorHandle::focus` does (issue #1126), anything else as a Tab move.
    fn restore_onto(&mut self, id: u64) {
        #[cfg(feature = "windowing")]
        if crate::editor::editor_for_doc(self.doc_key(), id).is_some() {
            self.try_focus_input(id);
            return;
        }
        self.focus_element(id);
    }

    /// The node the keyboard claim names, falling back to the DOM's own focused
    /// node for a claim the arbiter does not model as a node id.
    fn claim_node_or_dom_focus(&self) -> Option<u64> {
        let from_arbiter = match self.focus_target {
            FocusTarget::Input(id) | FocusTarget::Node(id) | FocusTarget::Select(id) => Some(id),
            #[cfg(feature = "windowing")]
            FocusTarget::Editor(id) => Some(id),
            _ => None,
        };
        from_arbiter.or_else(|| self.doc.as_ref()?.borrow().tree.interaction.focused_node)
    }

    /// Whether `node` is `root` or sits under it.
    fn node_is_self_or_descendant(&self, node: u64, root: u64) -> bool {
        let Some(doc) = &self.doc else { return false };
        let d = doc.borrow();
        let mut cur = Some(node);
        while let Some(id) = cur {
            if id == root {
                return true;
            }
            cur = d.tree.get(id).and_then(|n| n.parent);
        }
        false
    }

    /// Whether `node` could take the keyboard **right now** — the question
    /// `try_focus_input` does not ask before answering (issue #695).
    ///
    /// Its own acceptance rule (not disabled, and either an effective tabindex
    /// or a text control carrying `data-oninput`) plus the two facts it omits:
    /// the node is still **attached**, and it still has a **box**. A detached
    /// node keeps its last layout, so a visibility test alone would accept one;
    /// a node inside a closed overlay is attached with a zero box, so an
    /// attachment test alone would accept that. Both are ordinary at the moment
    /// an overlay closes.
    ///
    /// A rich-text editor's container counts too (issue #1126): it is what an
    /// overlay opened from a focused editor remembers as its opener, and
    /// `try_focus_input` gives it the keyboard as `EditorHandle::focus` does.
    fn node_can_take_focus_now(&self, node_id: u64) -> bool {
        let Some(doc) = &self.doc else { return false };
        let d = doc.borrow();
        let Some(node) = d.tree.get(node_id) else {
            return false;
        };
        if !rinch_core::dom::DomTree::is_connected(&*d, rinch_core::dom::NodeId(node_id)) {
            return false;
        }
        if !Self::node_is_visible(node) || Self::node_is_disabled_in_tree(&d.tree, node_id) {
            return false;
        }
        #[cfg(feature = "windowing")]
        if crate::editor::editor_for_doc(d.doc_key(), node_id).is_some() {
            return true;
        }
        Self::effective_tabindex(node).is_some()
            || (Self::node_takes_text_focus(node) && node.attributes().contains_key("data-oninput"))
    }

    /// Release the keyboard from `node_id`, if it still holds it — an
    /// overlay's close handing nothing back, and a parked release
    /// (`EditorHandle::blur`, [`Self::drain_focus_requests`]).
    ///
    /// The `holds` re-check is not ceremony: this runs a layout after the close
    /// that asked for it, and focus can move in between by a route that never
    /// touches the request slot — a pointer press claims its node immediately.
    /// The DOM's own `:focus` is cleared either way, so a closed overlay never
    /// keeps painting a focus ring.
    fn blur_node(&mut self, node_id: u64) {
        let holds = match self.focus_target {
            FocusTarget::Input(id) | FocusTarget::Node(id) | FocusTarget::Select(id) => {
                id == node_id
            }
            #[cfg(feature = "windowing")]
            FocusTarget::Editor(id) => id == node_id,
            _ => false,
        };
        if holds {
            self.set_focus_target(FocusTarget::None);
        }
        if let Some(doc) = &self.doc {
            let mut d = doc.borrow_mut();
            if d.tree.interaction.focused_node == Some(node_id) {
                d.set_focus_visible(node_id, false);
                d.update_focus(None);
            }
        }
        self.scene_dirty = true;
    }

    /// `showModal()`'s focusing steps over the subtree at `root` (issue #695):
    /// the `autofocus` descendant if there is one, else — under
    /// `FocusIntoPolicy::FirstFocusable` — the first Tab stop inside.
    ///
    /// **The focusable set is `collect_focusable_nodes_from`'s**, the same one
    /// `trap_focus` confines Tab to, so "where an opening dialog puts the
    /// keyboard" and "where Tab can take it afterwards" cannot disagree. That
    /// also buys the visibility and `disabled` filtering for free — including
    /// the `<fieldset disabled>` inheritance seeded from above `root`.
    ///
    /// `autofocus` is read by **presence**, HTML's rule for a boolean attribute
    /// (issue #612) and the rule `NodeHandle::write_attribute` writes for. It is
    /// looked for *within the focusable set* rather than in the raw tree, so
    /// `autofocus` on a hidden or disabled node falls through to the first real
    /// stop instead of moving focus nowhere.
    fn focus_into_subtree(&mut self, root: u64, policy: rinch_core::dom::FocusIntoPolicy) {
        let candidates = self.collect_focusable_nodes_from(root);
        let target = {
            let Some(doc) = &self.doc else { return };
            let d = doc.borrow();
            let autofocus = candidates.iter().copied().find(|&id| {
                d.tree
                    .get(id)
                    .is_some_and(|n| n.attributes().contains_key("autofocus"))
            });
            match (autofocus, policy) {
                (Some(id), _) => Some(id),
                (None, rinch_core::dom::FocusIntoPolicy::FirstFocusable) => {
                    candidates.first().copied()
                }
                (None, rinch_core::dom::FocusIntoPolicy::AutofocusOnly) => None,
            }
        };
        if let Some(id) = target {
            self.focus_element(id);
        }
    }

    /// Focus a specific element by node ID via Tab: an `<input>`/`<textarea>`,
    /// or a generic `tabindex >= 0` node (issue #228). Keyboard-driven, so the
    /// focused node gets the `:focus-visible` ring either way.
    fn focus_element(&mut self, node_id: u64) {
        let takes_text_focus = {
            let Some(doc) = &self.doc else { return };
            let d = doc.borrow();
            let Some(node) = d.tree.get(node_id) else {
                return;
            };
            Self::node_takes_text_focus(node)
        };

        // A blurred owner's user code (a `data-onchange` commit, a registered
        // target's `on_focus_lost`), held back until this node's DOM focus
        // state is installed below — the handler may mutate the DOM, and the
        // install must not race it (issue #147, the #244 review's rule).
        let mut pending_work = None;
        // Whether the arbiter actually *moved* onto this node. A re-focus of
        // the node that already holds the claim (Tab in a document with a
        // single focusable, a `request_focus` re-run) is not a new gain, and
        // announcing one would give a registered target a second
        // `on_focus_gained` with no `on_focus_lost` between them.
        let mut target_changed = false;
        if takes_text_focus {
            // `try_focus_input` takes focus through the arbiter (tears down any
            // prior surface / editor / input).
            self.try_focus_input(node_id);
        } else {
            // A generic focusable node: take focus through the arbiter too, so
            // the previous owner (an input's keys and IME included) is torn
            // down instead of lingering alongside a focus that went nowhere.
            let (changed, work) = self.set_focus_target_deferred(FocusTarget::Node(node_id));
            target_changed = changed;
            pending_work = work;
        }

        // Update DOM focus state and mark the keyboard focus ring — but only
        // when the arbiter actually claimed this node. `try_focus_input` bails
        // on a malformed `data-oninput` (or a vanished node); painting `:focus`
        // + the ring on a node that owns no keys would split the visual focus
        // from the keyboard focus.
        let claimed = matches!(
            self.focus_target,
            FocusTarget::Input(id) | FocusTarget::Node(id) if id == node_id
        );
        if claimed && let Some(doc) = &self.doc {
            let mut d = doc.borrow_mut();
            d.update_focus(Some(node_id));
            d.set_focus_visible(node_id, true);
            // Sequential focus navigation scrolls the new focus into view
            // (applied by `apply_scroll_into_view` after the next layout pass),
            // like browsers — Tab must never land on a control the user can't
            // see because it sits below the fold of a scroll container.
            d.request_scroll_into_view(rinch_core::dom::NodeId(node_id));
        }

        self.scene_dirty = true;
        // Installation complete: the blurred owner's callbacks, then the new
        // owner's. `notify_node_focus_gained` re-checks the arbiter, so an
        // `on_focus_lost` that moved focus again cannot produce a phantom gain.
        Self::fire_focus_work(pending_work);
        if claimed && target_changed {
            self.notify_node_focus_gained(node_id);
        }
    }

    /// Whether the generic node currently holding the keyboard is a
    /// `<select>` — the one focusable whose Enter/Space/Alt+Down opens a popup
    /// instead of dispatching a `data-rid` (issue #314).
    pub(crate) fn focused_node_is_select(&self) -> bool {
        let FocusTarget::Node(id) = self.focus_target else {
            return false;
        };
        self.doc
            .as_ref()
            .is_some_and(|doc| doc.borrow().tree.get(id).and_then(|n| n.tag()) == Some("select"))
    }

    /// Enter/Space on a keyboard-focused generic node (issue #228): dispatch
    /// the click handler of the nearest ancestor-or-self carrying a **live**
    /// `data-rid` (the same liveness probe as the pointer path — a freed
    /// handler must not swallow the key), with a `ClickContext` synthesized
    /// from the handler node's absolute rect, cursor at its center. A node with
    /// no live handler anywhere in its chain is a quiet no-op.
    fn activate_focused_node(&mut self, node_id: u64, vp_w: f32, vp_h: f32) {
        let Some(doc) = self.doc.clone() else {
            return;
        };
        // A focused `<select>` opens its own popup (issue #314). Without this
        // the walk below would keep going and fire the enclosing card's or
        // form's `data-rid` instead — a keyboard activation landing on
        // something the user was not aiming at.
        if doc.borrow().tree.get(node_id).and_then(|n| n.tag()) == Some("select") {
            self.open_select_popup(node_id, vp_w, vp_h);
            return;
        }
        let d = doc.borrow();
        let mut current = Some(node_id);
        // The link the walk goes through on its way to the handler, as the
        // pointer path records it (`events::click_link`): Enter on a focused
        // link names it.
        let mut link: Option<String> = None;
        while let Some(nid) = current {
            let Some(node) = d.tree.get(nid) else { break };
            if link.is_none()
                && node.tag() == Some("a")
                && let Some(href) = node.attributes().get("href")
            {
                link = Some(href.to_owned());
            }
            if let Some(rid_str) = node.attributes().get("data-rid")
                && let Ok(handler_id) = rid_str.parse::<usize>()
                && events::has_click_handler(events::EventHandlerId(handler_id))
            {
                // The same painted box the pointer path reports, through the
                // same helper — so Enter on a transformed element hands the
                // handler the rect a click on it would (#203).
                let (elem_x, elem_y, elem_w, elem_h) = painted_element_box(&d.tree, nid);

                events::set_click_context(events::ClickContext {
                    mouse_x: elem_x + elem_w / 2.0,
                    mouse_y: elem_y + elem_h / 2.0,
                    element_x: elem_x,
                    element_y: elem_y,
                    element_width: elem_w,
                    element_height: elem_h,
                    text_hit: events::TextHitInfo::default(),
                    viewport_width: vp_w,
                    viewport_height: vp_h,
                    button: events::MouseButton::Left,
                    modifiers: self.modifier_state(),
                });
                events::set_click_ancestors(Self::collect_click_ancestors(&d.tree, nid));

                drop(d);
                events::set_click_link(link);
                events::dispatch_event(events::EventHandlerId(handler_id));
                events::set_click_link(None);
                // The handler may have requested focus (e.g. opening a dialog
                // that focuses an input) — honor it like the pointer path does.
                // No layout has run since, so an overlay request is re-parked
                // rather than resolved against the pre-open tree (issue #695).
                self.drain_focus_requests(false);
                // And any pending set_selection_range()/select() (issue #552),
                // drained after the focus request above for the same reason.
                self.drain_pending_text_selection();
                self.scene_dirty = true;
                return;
            }
            current = node.parent;
        }
    }

    /// Whether a `FocusTarget::Node` claim still names a live, attached,
    /// focusable node. Node ids are recycled slab indices (the same hazard
    /// [`Self::live_focused_input_handler`] documents for inputs), so a claim
    /// that outlived its node must be dropped before it swallows Enter/Space,
    /// anchors Tab, or activates whatever unrelated node reused the slot.
    ///
    /// A **registered** focus target (issue #147) is excused only the
    /// *attribute* half of the probe: its unmount deregisters through the scope
    /// cleanup, which is a push notification rather than a guess, so a live
    /// registration stands in for the `tabindex` that a mid-flight re-render may
    /// momentarily not have written yet. It is **not** excused the attachment
    /// check below — a registration whose node was detached (registered outside
    /// a render scope, or removed with `remove_child` while its scope lives on)
    /// would otherwise own the keyboard forever and let Enter activate a
    /// `data-rid` in a subtree that is no longer in the document.
    ///
    /// Neither path closes the recycled-slot window (issue #304): a slot reused
    /// by another focusable node — or re-registered by a *different* widget —
    /// still passes, and that widget starts receiving `on_key` without ever
    /// having been announced an `on_focus_gained`. Closing it needs a
    /// registration identity (a generation counter), not a sharper probe.
    fn node_target_is_live(&self, node_id: u64) -> bool {
        // A registered target `set_inner_html` freed (#1509): dead whatever
        // node `rinch-dom` minted on its id since.
        if crate::focus_registry::was_freed(self.doc_key(), node_id) {
            return false;
        }
        let registered = crate::focus_registry::is_registered(self.doc_key(), node_id);
        let Some(doc) = &self.doc else { return false };
        let d = doc.borrow();
        let focusable = registered
            || d.tree
                .get(node_id)
                .and_then(Self::effective_tabindex)
                .is_some();
        if !focusable {
            return false;
        }
        // Attached to the root? A detached node keeps its slab slot (and its
        // attributes) but must not stay focus-owner.
        let mut cur = Some(node_id);
        while let Some(nid) = cur {
            if nid == 0 {
                return true;
            }
            cur = d.tree.get(nid).and_then(|n| n.parent);
        }
        false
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

    /// Programmatically focus an element by node ID (`request_focus` /
    /// `NodeHandle::focus()` land here).
    ///
    /// For a text field ([`Self::node_takes_text_focus`]: a text control by
    /// its element, or a `data-oninput` control), sets up the full input
    /// focus state (handler ID if any, editable state, cursor) — the programmatic equivalent of
    /// clicking it. For a generic `tabindex >= 0` node, takes Node focus
    /// through the arbiter (issue #228). Programmatic focus is not
    /// keyboard-driven, so it does not set the `:focus-visible` ring.
    pub(crate) fn try_focus_input(&mut self, node_id: u64) {
        let Some(doc) = &self.doc else { return };
        let d = doc.borrow();
        let Some(node) = d.tree.get(node_id) else {
            return;
        };

        // A disabled control takes no focus at all, programmatic included, and
        // an `<input>` is no exception (issue #315) — the check sits above the
        // branch so it covers the input and generic-node paths alike.
        if Self::node_is_disabled_in_tree(&d.tree, node_id) {
            return;
        }

        // A rich-text editor's container (`EditorHandle::focus`, or a
        // `NodeHandle::focus` on the container): take the keyboard as a press
        // in it does — through the arbiter, which tears the previous owner
        // down — but leave the selection where it is, and ask for no scroll
        // (`EditorHandle::scroll_into_view` is the app's to ask for); a caret
        // scroll the handle already owes is performed by the caret pass. The
        // overlay pass draws its caret or highlight; its layout is current or
        // the next frame's resolve makes it so, as after a click.
        #[cfg(feature = "windowing")]
        if crate::editor::editor_for_doc(d.doc_key(), node_id).is_some() {
            drop(d);
            self.set_focus_target(FocusTarget::Editor(node_id));
            self.editor_goal_x = None;
            self.refresh_editor_overlays();
            self.scene_dirty = true;
            return;
        }

        // Route by **tag** first, `data-oninput` second (issue #424). A
        // `<select>` with a change handler writes `data-oninput` like any other
        // control an app listens to, and branching on the attribute alone
        // installed an `EditableState` over the select's `value` — Tab onto it
        // made it a typable text field. A text control the app does not
        // listen to is a text field too (#2585). See `node_takes_text_focus`.
        if !Self::node_takes_text_focus(node) {
            // Any effective tabindex makes a node programmatically focusable —
            // including negative ones: `tabindex="-1"` is the standard
            // focusable-but-not-tabbable idiom (`element.focus()` into a
            // just-opened dialog), and only the Tab collector excludes it. The
            // tag-implied ones (issue #252) count too, which is how a focused
            // `<select>` lands here as `FocusTarget::Node` — closed, like a
            // browser, and opened by Enter/Space/Alt+Down.
            // (Disabled was already refused above, for both branches.)
            let focusable = Self::effective_tabindex(node).is_some();
            drop(d);
            if focusable {
                // Deferred for the same reason the input path below defers its
                // commit: the blurred owner's callback is user code and must
                // not run before this node's DOM focus is installed.
                let (changed, work) = self.set_focus_target_deferred(FocusTarget::Node(node_id));
                if let Some(doc) = &self.doc {
                    doc.borrow_mut().update_focus(Some(node_id));
                }
                self.scene_dirty = true;
                Self::fire_focus_work(work);
                // Only a real transition is a gain: re-focusing the node that
                // already holds the claim must not announce a second
                // `on_focus_gained` with no `on_focus_lost` between them.
                if changed {
                    self.notify_node_focus_gained(node_id);
                }
            }
            return;
        }
        let Some(handler_id) = Self::text_field_handler(node) else {
            return;
        };
        let value = rinch_dom::form_control::control_value(&d.tree.nodes, node_id)
            .map(|v| v.into_owned())
            .unwrap_or_default();
        // The selection the control shows when it gains the keyboard is the
        // one `NodeHandle::selection_range()` reads for it now (issue #1678):
        // a range set on it before focus, the one it had when it last lost
        // the keyboard, the end after a `value` write, else the start — as a
        // browser's `focus()` keeps the control's own selection.
        let kept_selection =
            rinch_core::dom::DomFocus::text_selection_range(&*d, rinch_core::dom::NodeId(node_id));
        drop(d);

        // Take input focus through the arbiter (tears down a prior surface / CE /
        // editor / different input; re-focusing the same input is a no-op). The
        // blurred input's change commit is deferred until this input's state is
        // installed below — the handler is user code and may rewrite the very
        // input being focused (#244 review).
        let (focus_changed, work) = self.set_focus_target_deferred(FocusTarget::Input(node_id));

        // Move DOM `:focus` too, like the generic-node branch above — the
        // programmatic path has no mousedown to do it, and the Node teardown
        // may just have blurred the previous holder, so skipping this would
        // leave the newly focused input matching no `:focus` CSS at all.
        if let Some(doc) = &self.doc {
            doc.borrow_mut().update_focus(Some(node_id));
        }

        // Same as the click path: re-focusing the already-focused input must not
        // let a pending programmatic write pass for a user edit (issue #238).
        self.adopt_focused_input_value_from_dom();
        self.focused_input_handler_id = handler_id;
        self.focused_input_value = value.clone();
        self.focused_input_node_id = Some(node_id);
        if focus_changed {
            // A fresh gesture: snapshot the commit baseline (issue #226) —
            // re-focusing the already-focused input continues its gesture.
            self.focused_input_baseline = value.clone();
        }

        // Create EditableState with the control's own selection (above) —
        // a `set_selection_range()`/`select()` that reached it before it was
        // focused (issue #552) included, as a browser's own pre-armed
        // `setSelectionRange()` shows the first time the control is focused.
        // A control with no readable selection (`email`, `number`) gets the
        // caret at the end.
        self.pending_text_selection.remove(&node_id);
        let mut state = EditableState::new(StringDocument::with_text(&value));
        state.selection = match kept_selection {
            Some((start, end, direction)) => {
                let start_byte = utf16_units_to_byte_offset(&value, start);
                let end_byte = utf16_units_to_byte_offset(&value, end);
                selection_for_range(direction, start_byte, end_byte)
            }
            None => Selection::cursor(value.len()),
        };
        self.focused_input_state = Some(state);
        self.sync_input_cursor_to_dom();
        self.scene_dirty = true;

        // Installation complete: fire the blurred input's commit, then adopt
        // any rewrite its handler made to this input (a no-op when the DOM
        // value already matches).
        let commit_fired = Self::fire_focus_work(work);
        if commit_fired {
            self.adopt_focused_input_value_from_dom();
            self.focused_input_baseline = self.focused_input_value.clone();
        }
    }

    /// Adopt a programmatic `value` write to the focused `<input>` into the
    /// editable state (issue #238).
    ///
    /// Every write that is not the runtime's own — a `value_fn` effect, a
    /// normalizing `oninput`, a swatch pick, a timer — goes through the
    /// `DomDocument` trait and lands only on the attribute paint reads. The
    /// keystrokes edit `focused_input_state`, so without this the next key
    /// edits stale text and `sync_input_cursor_to_dom` paints it back over
    /// the write. Called after every edit command's dispatch, at the IME
    /// commit/cancel, at the commit boundaries that used to rebuild the
    /// state, and once per frame resolve; a string compare when nothing
    /// changed.
    ///
    /// The text is spliced in place (`EditableState::adopt_text`) — never
    /// rebuilt — and the selection is mapped through the rewrite so the caret
    /// keeps its logical place.
    ///
    /// A write adopted here **clears the field's undo and redo history**, as a
    /// browser does for any script write to `.value` (measured in Chrome 153;
    /// issue #288): it is not the user's edit, so undo must not bring back the
    /// text an app cleared after a submit. The one exception is the rewrite a
    /// field's own `oninput` makes in answer to a keystroke, which
    /// `handle_input_edit_command` adopts through
    /// [`Self::adopt_focused_input_rewrite_from_dom`] and folds into that
    /// keystroke's undo step. While an IME
    /// composition is in flight the write is deferred (moving the caret under
    /// the composition would corrupt it) and applied when it ends.
    ///
    /// The `data-onchange` baseline (issue #226) follows the browser's dirty
    /// flag: a write that lands before any user edit in this gesture moves the
    /// baseline with the value, so a purely programmatic change never commits;
    /// a write after a user edit leaves the baseline, so the gesture still
    /// commits — with the rewritten text.
    pub(crate) fn adopt_focused_input_value_from_dom(&mut self) {
        self.adopt_focused_input_dom_value(false);
    }

    /// [`Self::adopt_focused_input_value_from_dom`] for the rewrite a field's
    /// `oninput` made in answer to the command being dispatched: recorded on
    /// the undo stack rather than clearing it, so the caller can fold it into
    /// the command's step (issue #288).
    fn adopt_focused_input_rewrite_from_dom(&mut self) {
        self.adopt_focused_input_dom_value(true);
    }

    fn adopt_focused_input_dom_value(&mut self, keeps_history: bool) {
        let FocusTarget::Input(node_id) = self.focus_target else {
            return;
        };
        let Some(doc) = &self.doc else { return };
        // Compare before cloning: this runs once per frame for as long as any
        // field holds focus, and the common case is "nothing was written".
        let dom_value = {
            let d = doc.borrow();
            if d.tree.get(node_id).is_none() {
                return;
            }
            // Through `control_value`, as focus read it (#1159). A textarea
            // whose `value` attribute is removed holds "" and stays dirty
            // (#1222), as rinch-web's does; it does not return to its text
            // children.
            let dom =
                rinch_dom::form_control::control_value(&d.tree.nodes, node_id).unwrap_or_default();
            let dom: &str = dom.as_ref();
            if dom == self.focused_input_value && self.focused_input_deferred_value.is_none() {
                return;
            }
            dom.to_string()
        };
        if self.focused_input_preedit.is_some() {
            // Composition in flight: hold the write; the latest one wins.
            if dom_value != self.focused_input_value {
                self.focused_input_deferred_value = Some(dom_value);
                // Hold the write back from the DOM as well, not just from the
                // engine. The painter splices the preedit into the `value`
                // attribute at the `data-cursor-pos` offset, and those caret
                // attributes still index the *engine* text — a `value` the
                // offsets don't index draws the composition in the wrong place
                // and, when the offset lands inside a multi-byte char, panics
                // the slice. Restoring the engine text keeps the node coherent
                // until the composition ends; this also matches the web
                // backend, where a deferred write never reaches `.value`.
                self.sync_input_cursor_to_dom();
            }
            // NOTE: an app write that happens to equal the engine text cannot be
            // told apart from the restore above, so it does not cancel an
            // outstanding deferral. Every write that actually differs does
            // replace it, so "the latest write wins" holds for all of them.
            return;
        }
        let value = self
            .focused_input_deferred_value
            .take()
            .unwrap_or(dom_value);
        if value == self.focused_input_value {
            return;
        }
        let pristine_textarea = self.doc.as_ref().is_some_and(|doc| {
            doc.borrow()
                .tree
                .get(node_id)
                .is_some_and(rinch_dom::form_control::is_pristine_textarea)
        });
        let Some(state) = self.focused_input_state.as_mut() else {
            return;
        };
        if pristine_textarea {
            // The children changed under a field nobody has edited: its
            // default value moved, and with it the value. Chrome 153 keeps
            // the selection's offsets (in UTF-16 units), clamped to the new
            // text, where a `value` write maps them through the rewrite
            // (#1186).
            replace_keeping_offsets(state, &value);
        } else {
            state.adopt_text(&value);
        }
        if !keeps_history {
            state.undo_stack.clear();
        }
        if self.focused_input_value == self.focused_input_baseline {
            self.focused_input_baseline = value.clone();
        }
        self.focused_input_value = value;
        self.sync_input_cursor_to_dom();
        self.scene_dirty = true;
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

    /// Update the DOM `value` attribute on the focused input element.
    ///
    /// This keeps the DOM in sync with the accumulated text so that
    /// subsequent clicks re-read the correct value, and the renderer
    /// paints the current text.
    fn update_focused_input_dom_value(&self, handler_id: usize, value: &str) {
        if let Some(doc) = &self.doc {
            let mut d = doc.borrow_mut();
            // Find the node ID first (immutable scan)
            let target_id = d.tree.nodes.iter().find_map(|(id, node)| {
                node.attributes()
                    .get("data-oninput")
                    .and_then(|s| s.parse::<usize>().ok())
                    .filter(|&h| h == handler_id)
                    .map(|_| id)
            });
            // Then mutate with the known ID
            if let Some(node_id) = target_id {
                if let Some(node) = d.tree.nodes.get_mut(node_id) {
                    node.write_attribute("value", value);
                    node.dirty.insert(rinch_dom::DirtyFlags::PAINT);
                }
                d.tree.damage.paint_dirty_nodes.push(node_id);
                d.tree.invalidation.dirty_nodes.insert(node_id);
                d.note_field_value_changed(node_id);
            }
        }
    }
}

/// Replace `state`'s text with `new`, keeping each selection end at the same
/// UTF-16 offset (a browser's `selectionStart`), clamped to `new` — how Chrome
/// 153 moves the caret when a pristine textarea's default value changes
/// (#1186). An offset that falls inside a surrogate pair lands before it.
fn replace_keeping_offsets(state: &mut EditableState<StringDocument>, new: &str) {
    let old = state.document.to_text();
    let utf16_at = |byte: usize| -> usize {
        let byte = byte.min(old.len());
        let byte = (0..=byte)
            .rev()
            .find(|&b| old.is_char_boundary(b))
            .unwrap_or(0);
        old[..byte].encode_utf16().count()
    };
    let byte_at = |units: usize| -> usize {
        let mut seen = 0;
        for (b, ch) in new.char_indices() {
            if seen + ch.len_utf16() > units {
                return b;
            }
            seen += ch.len_utf16();
        }
        new.len()
    };
    let anchor = byte_at(utf16_at(state.selection.anchor.0));
    let head = byte_at(utf16_at(state.selection.head.0));
    state.document = StringDocument::with_text(new);
    state.selection = Selection::new(anchor, head);
}

/// Convert a **UTF-16 code-unit** offset into `text` to a byte offset —
/// [`DomFocus::set_selection_range`](rinch_core::dom::DomFocus::set_selection_range)'s
/// unit, matching the DOM's own `setSelectionRange` (issue #552). `units`
/// past the text's end clamps to `text.len()`, as `byte_at` in
/// [`replace_keeping_offsets`] does for the same reason.
fn utf16_units_to_byte_offset(text: &str, units: usize) -> usize {
    let mut seen = 0;
    for (b, ch) in text.char_indices() {
        if seen + ch.len_utf16() > units {
            return b;
        }
        seen += ch.len_utf16();
    }
    text.len()
}

/// The [`Selection`] for a `[start, end)` byte range with the given
/// [`SelectionDirection`](rinch_core::dom::SelectionDirection) (issue #552):
/// `start`/`end` out of order are swapped first, as a browser's own
/// `setSelectionRange` does, then `Backward` puts the anchor at the high end
/// and the head at the low end, `Forward`/`None` the other way around (see
/// `SelectionDirection`'s doc comment for why `None` is not distinguished from
/// `Forward` here).
fn selection_for_range(
    direction: rinch_core::dom::SelectionDirection,
    start_byte: usize,
    end_byte: usize,
) -> Selection {
    let lo = start_byte.min(end_byte);
    let hi = start_byte.max(end_byte);
    match direction {
        rinch_core::dom::SelectionDirection::Backward => Selection::new(hi, lo),
        _ => Selection::new(lo, hi),
    }
}

/// The word around a caret, as `(start, end)` byte offsets, or `None` when
/// the caret touches no word character on either side. A word character is a
/// letter, digit or `_`; a caret *between* two characters belongs to the word
/// on either side of it (the right one first), so a caret at a word's start or
/// end selects that word rather than its neighbour. The word is the rich
/// editor's ([`rinch_words::text_word_at`], #1619): `3.14` and `don't` are one
/// word, `foo-bar` two. `caret` is clamped to the text and snapped back to a
/// char boundary.
pub(crate) fn word_around(text: &str, caret: usize) -> Option<(usize, usize)> {
    rinch_words::text_word_at(text, caret)
}

#[cfg(all(test, software_shell))]
mod resize_vs_scrollbar_tests {
    //! A borderless window's resize inset does not swallow the scrollbar
    //! thumb (#399, #420).
    //!
    //! The press target is read out of the **rasterised frame** — where the
    //! grey thumb pixels actually are — rather than derived, because the whole
    //! complaint is that the thing you can see is not the thing you can press.

    use super::scrollbar_drag_pixel_tests::{thumb_centre, thumb_span};
    use super::*;
    use rinch_core::element::WindowProps;

    const SIZE: (u32, u32) = (800, 600);

    /// The `BorderlessWindow` shape that reproduces the bug: a resizable
    /// borderless window at the shell's default 8px inset, whose whole client
    /// area is one scroll container flush with every edge. The thumb is then
    /// painted in `[792, 798)` and the East resize zone is `x > 792`.
    fn app() -> RinchApp {
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute(
                "style",
                "position: relative; width: 800px; height: 600px; background: white",
            );
            let container = scope.create_element("div");
            container.set_attribute(
                "style",
                "position: absolute; left: 0; top: 0; width: 800px; height: 600px; \
                 overflow-y: auto; background: white",
            );
            let content = scope.create_element("div");
            content.set_attribute("style", "width: 100%; height: 2000px; background: white");
            container.append_child(&content);
            root.append_child(&container);
            root
        });
        app.set_window_props(WindowProps {
            borderless: true,
            resizable: true,
            resize_inset: Some(8.0),
            ..Default::default()
        });
        app.mount_component(800.0, 600.0);
        app.resolve_and_repaint(800.0, 600.0);
        app
    }

    fn press(app: &mut RinchApp, x: f32, y: f32) -> Vec<AppAction> {
        app.handle_event(
            PlatformEvent::MouseDown {
                x,
                y,
                button: rinch_platform::MouseButton::Left,
            },
            SIZE,
            1.0,
        )
    }

    fn resize_direction(actions: &[AppAction]) -> Option<rinch_platform::ResizeDirection> {
        actions.iter().find_map(|a| match a {
            AppAction::DragResizeWindow(d) => Some(*d),
            _ => None,
        })
    }

    fn hover_cursor(app: &mut RinchApp, x: f32, y: f32) -> Option<rinch_platform::CursorStyle> {
        app.handle_event(PlatformEvent::MouseMove { x, y }, SIZE, 1.0)
            .iter()
            .find_map(|a| match a {
                AppAction::SetCursor(c) => Some(*c),
                _ => None,
            })
    }

    /// The whole of #399/#420: a press dead-centre of the painted thumb.
    #[test]
    fn a_press_on_the_painted_thumb_scrolls_instead_of_resizing() {
        let mut app = app();
        let y = thumb_centre(&mut app, 800.0) as f32;
        // The thumb is painted inside the East resize zone — that is the
        // premise, so state it rather than assume it.
        let x = 795.0;
        assert_eq!(
            super::hit_testing::detect_resize_edge(x, y, 800.0, 600.0, 8.0),
            Some(rinch_platform::ResizeDirection::East),
            "the press must be inside the resize zone, or this test proves nothing"
        );

        let actions = press(&mut app, x, y);
        assert_eq!(
            resize_direction(&actions),
            None,
            "a press on the visible thumb must not resize the window"
        );
        assert!(
            app.scrollbar_drag.is_some(),
            "and it must arm the scrollbar drag instead"
        );
    }

    /// The cursor is the same decision at a different call site, so it gets its
    /// own assertion rather than riding on the press's.
    #[test]
    fn hovering_the_painted_thumb_does_not_show_a_resize_cursor() {
        let mut app = app();
        let y = thumb_centre(&mut app, 800.0) as f32;
        assert_ne!(
            hover_cursor(&mut app, 795.0, y),
            Some(rinch_platform::CursorStyle::EResize),
            "the pointer over a thumb is not over a resize handle"
        );
    }

    /// The other half of "what you can see, you can grab": the edge is still a
    /// resize handle everywhere the thumb is not.
    #[test]
    fn a_press_on_the_empty_track_below_the_thumb_still_resizes() {
        let mut app = app();
        let (_, thumb_bottom) = thumb_span(&mut app, 800.0);
        // Clear of the thumb and clear of the bottom corner zone.
        let y = (thumb_bottom + 40.0) as f32;
        assert!(y < 600.0 - 8.0, "still on the edge, not in the corner");

        assert_eq!(
            resize_direction(&press(&mut app, 795.0, y)),
            Some(rinch_platform::ResizeDirection::East),
            "the empty part of the edge is still a resize handle"
        );
        assert_eq!(
            hover_cursor(&mut app, 795.0, y),
            Some(rinch_platform::CursorStyle::EResize),
            "and still shows the resize cursor"
        );
    }

    /// A corner never yields, so a diagonal resize stays reachable however tall
    /// the thumb grows. At scroll 0 the thumb starts 2px down, so the top-right
    /// corner square is thumb.
    #[test]
    fn the_top_right_corner_resizes_even_where_the_thumb_is_painted() {
        let mut app = app();
        let (thumb_top, _) = thumb_span(&mut app, 800.0);
        assert!(
            thumb_top < 8.0,
            "the thumb must reach into the corner square for this to bite, top {thumb_top}"
        );
        assert_eq!(
            resize_direction(&press(&mut app, 795.0, 4.0)),
            Some(rinch_platform::ResizeDirection::NorthEast),
            "the corner is the resize's, thumb or no thumb"
        );
    }

    /// A window with no scroll container at its edge is untouched: the whole
    /// inset is still a resize handle.
    #[test]
    fn an_edge_with_no_scrollbar_on_it_is_unaffected() {
        let mut app = app();
        // The left edge has no bar on it at all.
        assert_eq!(
            resize_direction(&press(&mut app, 4.0, 300.0)),
            Some(rinch_platform::ResizeDirection::West)
        );
    }

    /// Every pin above presses at scroll 0, where `thumb_start(scroll)` and
    /// `thumb_start(0)` coincide — so a `pointer_on_scrollbar_thumb` that
    /// ignores the scroll offset (the thumb always tested at its scroll-0
    /// position) passes all of them; review mutation-testing found exactly
    /// that mutant alive. In any *scrolled* window it is the original bug
    /// back again: the mid-track thumb you can see resizes the window, and
    /// the empty track where the thumb sat at scroll 0 steals the resize
    /// press for the bar. This presses a scrolled window on both spots.
    #[test]
    fn a_scrolled_thumb_wins_where_it_is_painted_not_where_scroll_zero_put_it() {
        let mut app = app();
        // Scroll halfway down: 2000px of content in a 600px window leaves
        // max_scroll = 1400, so the painted thumb moves well clear of the
        // span it held at scroll 0.
        app.handle_event(
            PlatformEvent::MouseWheel {
                x: 400.0,
                y: 300.0,
                delta_x: 0.0,
                delta_y: -700.0,
            },
            SIZE,
            1.0,
        );
        let (thumb_top, thumb_bottom) = thumb_span(&mut app, 800.0);
        // The probe for the vacated track, and the premises that make it
        // probative: inside the span the thumb held at scroll 0 (which ran
        // [margin, margin + thumb_len)), above the thumb as painted now, and
        // clear of the window's top-right *resize* corner (`resize_inset` 8px
        // square) — this window has one bar, so no scrollbar corner applies.
        let old_y = 100.0_f32;
        let thumb_len = thumb_bottom - thumb_top;
        assert!(
            f64::from(old_y) < 2.0 + thumb_len && f64::from(old_y) < thumb_top,
            "the probe must be where the thumb was and no longer is \
             (scroll-0 span [2, {:.1}), painted top {thumb_top})",
            2.0 + thumb_len,
        );

        // The vacated track is empty edge: it resizes, and arms no drag. This
        // press returns before any scroll state changes, so the span read
        // above stays valid for the second half.
        let actions = press(&mut app, 795.0, old_y);
        assert_eq!(
            resize_direction(&actions),
            Some(rinch_platform::ResizeDirection::East),
            "the track the thumb has scrolled away from is a resize handle"
        );
        assert!(
            app.scrollbar_drag.is_none(),
            "and no scrollbar drag is armed there"
        );

        // The thumb where it is *painted* — mid-track — goes to the scrollbar.
        let y = ((thumb_top + thumb_bottom) / 2.0) as f32;
        assert_eq!(
            super::hit_testing::detect_resize_edge(795.0, y, 800.0, 600.0, 8.0),
            Some(rinch_platform::ResizeDirection::East),
            "the press must be inside the resize zone, or this test proves nothing"
        );
        let actions = press(&mut app, 795.0, y);
        assert_eq!(
            resize_direction(&actions),
            None,
            "a press on the visible mid-track thumb must not resize the window"
        );
        assert!(
            app.scrollbar_drag.is_some(),
            "and it must arm the scrollbar drag instead"
        );
    }

    /// #483: once a thumb drag is armed, every subsequent move belongs to it
    /// until release — including a move that overshoots the track end, where
    /// the thumb has saturated at `max_scroll` but the pointer keeps going.
    /// Before the fix the resize-cursor branch ran first and swallowed that
    /// move: the cursor flipped to a resize arrow and the scroll stayed
    /// behind where the pointer actually was.
    #[test]
    fn a_drag_past_the_track_end_tracks_instead_of_showing_a_resize_cursor() {
        let mut app = app();
        let y = thumb_centre(&mut app, 800.0) as f32;
        let x = 795.0;
        press(&mut app, x, y);
        assert!(
            app.scrollbar_drag.is_some(),
            "precondition: the press must arm the scrollbar drag"
        );
        let node_id = app.scrollbar_drag.as_ref().unwrap().node_id;

        // Far past the thumb's own extent — the content has 1400px of scroll
        // range and the thumb is short, so this move overshoots it by a wide
        // margin — but still inside the plain East edge, short of the
        // bottom-right corner square (`y > 592` there) so the two
        // reproductions stay distinct.
        let overshoot_y = 585.0;
        assert_eq!(
            super::hit_testing::detect_resize_edge(x, overshoot_y, 800.0, 600.0, 8.0),
            Some(rinch_platform::ResizeDirection::East),
            "the probe must be inside the resize zone, or this test proves nothing"
        );

        let cursor = hover_cursor(&mut app, x, overshoot_y);
        assert_ne!(
            cursor,
            Some(rinch_platform::CursorStyle::EResize),
            "a live scrollbar drag must not be preempted by the resize cursor"
        );
        assert!(
            app.scrollbar_drag.is_some(),
            "the drag must still be armed after the overshoot move"
        );

        let max_scroll = 2000.0 - 600.0;
        let d = app.doc.as_ref().unwrap().borrow();
        assert_eq!(
            d.tree.get(node_id).unwrap().scroll_offset.1,
            max_scroll,
            "the scroll must clamp to max_scroll on overshoot, not drop the move"
        );
    }

    /// #483's other reproduction: the corner square never yields to the
    /// thumb by design (#439), so it is exactly where the resize-cursor
    /// branch used to win over an armed drag.
    #[test]
    fn a_drag_into_the_corner_square_tracks_instead_of_resizing() {
        let mut app = app();
        let y = thumb_centre(&mut app, 800.0) as f32;
        let x = 795.0;
        press(&mut app, x, y);
        assert!(
            app.scrollbar_drag.is_some(),
            "precondition: the press must arm the scrollbar drag"
        );
        let node_id = app.scrollbar_drag.as_ref().unwrap().node_id;

        let corner = (795.0, 599.0);
        assert_eq!(
            super::hit_testing::detect_resize_edge(corner.0, corner.1, 800.0, 600.0, 8.0),
            Some(rinch_platform::ResizeDirection::SouthEast),
            "the probe must be inside the resize corner, or this test proves nothing"
        );

        let cursor = hover_cursor(&mut app, corner.0, corner.1);
        assert_ne!(
            cursor,
            Some(rinch_platform::CursorStyle::SeResize),
            "a live scrollbar drag must not show a resize cursor even in the corner square"
        );
        assert!(
            app.scrollbar_drag.is_some(),
            "the drag must still be armed after the move into the corner"
        );

        let max_scroll = 2000.0 - 600.0;
        let d = app.doc.as_ref().unwrap().borrow();
        assert_eq!(
            d.tree.get(node_id).unwrap().scroll_offset.1,
            max_scroll,
            "the move into the corner must still reach the drag and clamp the scroll"
        );
    }
}

#[cfg(all(test, software_shell))]
mod scrollbar_drag_pixel_tests {
    //! A drag moves the *painted* thumb as far as the pointer moved (#400).
    //!
    //! The oracle is the rasterised frame, not a second copy of the geometry:
    //! the whole defect was two derivations of the same track agreeing with
    //! neither the screen nor each other, so a test that asks
    //! `scrollbar::scrollbars` where the thumb is would pass whatever those
    //! two did. These press the bar, drag it, and measure where the grey
    //! pixels went.

    use super::*;

    const SIZE: (u32, u32) = (800, 600);

    /// A thumb pixel: 40% black composited over the container's white
    /// background, so opaque mid-grey. The bare track is white and the page
    /// outside is white too, so nothing else in the scanned column matches.
    pub(super) fn is_thumb(p: [u8; 4]) -> bool {
        p[3] > 200 && p[0] > 100 && p[0] < 200 && p[1] == p[0] && p[2] == p[0]
    }

    /// The vertical centre of the painted thumb, in device pixels.
    pub(super) fn thumb_centre(app: &mut RinchApp, container_w: f32) -> f64 {
        let (first, last) = thumb_span(app, container_w);
        // The centre rather than an edge, so the antialiased round caps cancel
        // instead of biasing the answer.
        (first + last) / 2.0
    }

    /// The first and last painted thumb rows in the column through the thumb's
    /// middle, in device pixels.
    pub(super) fn thumb_span(app: &mut RinchApp, container_w: f32) -> (f64, f64) {
        // What a real frame does: resolve, then paint. `build_pixels` skips
        // painting entirely unless `scene_dirty`, which `resolve_and_repaint`
        // is what sets — the shell reaches here via `AppAction::RequestRedraw`.
        app.resolve_and_repaint(SIZE.0 as f32, SIZE.1 as f32);
        app.has_previous_frame = false; // full repaint, no dirty-region cache
        let (pixels, w, h) = app.build_pixels(1.0, SIZE, false);
        // The thumb is `THICKNESS` wide, `MARGIN` in from the container's right
        // edge; the container sits at the document origin.
        let cx = (container_w as f64
            - rinch_dom::paint::scrollbar::MARGIN
            - rinch_dom::paint::scrollbar::THICKNESS / 2.0) as u32;
        assert!(cx < w, "scan column inside the surface");
        let (mut first, mut last) = (None::<u32>, None::<u32>);
        for y in 0..h {
            let i = ((y * w + cx) * 4) as usize;
            if is_thumb([pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]) {
                first.get_or_insert(y);
                last = Some(y);
            }
        }
        let (first, last) = (
            first.expect("a thumb is painted in the scanned column"),
            last.unwrap(),
        );
        (first as f64, last as f64)
    }

    /// Mount one scroll container at the document origin and return the app.
    fn mount(container_style: &str, content_style: &str) -> RinchApp {
        let container_style = format!("position: absolute; left: 0; top: 0; {container_style}");
        let content_style = content_style.to_string();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute(
                "style",
                "position: relative; width: 800px; height: 600px; background: white",
            );
            let container = scope.create_element("div");
            container.set_attribute("style", &container_style);
            let content = scope.create_element("div");
            content.set_attribute("style", &content_style);
            container.append_child(&content);
            root.append_child(&container);
            root
        });
        app.mount_component(800.0, 600.0);
        app.resolve_and_repaint(800.0, 600.0);
        app
    }

    fn press(app: &mut RinchApp, x: f32, y: f32) {
        app.handle_event(
            PlatformEvent::MouseDown {
                x,
                y,
                button: rinch_platform::MouseButton::Left,
            },
            SIZE,
            1.0,
        );
    }

    fn drag_to(app: &mut RinchApp, x: f32, y: f32) {
        app.handle_event(PlatformEvent::MouseMove { x, y }, SIZE, 1.0);
    }

    /// The 20px minimum thumb. 100px of a 800px document leaves a thumb of 12,
    /// which paint draws at 20 — so the thumb can travel 76px, not the 84 a
    /// track-length ratio assumes. The input path never knew about the clamp,
    /// so the thumb *lagged*: before this fix a 40px drag moved it 36.2px.
    #[test]
    fn dragging_a_min_clamped_thumb_moves_it_as_far_as_the_pointer() {
        let mut app = mount(
            "width: 200px; height: 100px; overflow-y: auto; background: white",
            "width: 40px; height: 800px; background: white",
        );

        // Press at the very top of the track: jump-to-click lands on 0.
        press(&mut app, 196.0, 2.0);
        let before = thumb_centre(&mut app, 200.0);

        drag_to(&mut app, 196.0, 42.0);
        let after = thumb_centre(&mut app, 200.0);

        let moved = after - before;
        assert!(
            (moved - 40.0).abs() <= 1.0,
            "a 40px drag must move the painted thumb 40px, moved {moved}"
        );
        // The pre-fix answer, stated so this test is known to bite.
        assert!(
            moved > 38.0,
            "36.2px was the pre-fix answer, and it must not pass"
        );
    }

    /// The other half: paint measures the track across the container's
    /// **border box** and the input path used to measure it across the
    /// **content box**, so any border or padding separated them. Here a 4px
    /// border makes the two tracks 96 and 88 — before this fix a 30px drag
    /// moved the thumb 32.7px, i.e. it ran *ahead* of the pointer.
    #[test]
    fn dragging_the_thumb_of_a_bordered_container_moves_it_as_far_as_the_pointer() {
        let mut app = mount(
            "box-sizing: border-box; width: 200px; height: 100px; border: 4px solid white; \
             overflow-y: auto; background: white",
            "width: 40px; height: 300px; background: white",
        );

        press(&mut app, 196.0, 2.0);
        let before = thumb_centre(&mut app, 200.0);

        drag_to(&mut app, 196.0, 32.0);
        let after = thumb_centre(&mut app, 200.0);

        let moved = after - before;
        assert!(
            (moved - 30.0).abs() <= 1.0,
            "a 30px drag must move the painted thumb 30px, moved {moved}"
        );
        assert!(
            moved < 32.0,
            "32.7px was the pre-fix answer, and it must not pass"
        );
    }
}

/// The drag ghost's contribution to the software renderer's dirty region (#173).
///
/// The ghost is blitted into the framebuffer after the document paint, so no
/// DOM node owns its pixels and `compute_dirty_region` cannot see them. The
/// frame that stops drawing the ghost therefore has to be told, by hand, to
/// clear where it used to be.
///
/// Gated on `software_shell`, which every `windowing` build sets, with the GPU
/// renderer or without it (`build.rs`), so these run under `cargo test
/// --workspace` and in CI's software-only `feature-gated` lines alike.
#[cfg(all(test, software_shell))]
mod drag_ghost_dirty_region_tests {
    use super::*;
    use peniko::kurbo::Rect;

    /// The box of a `w` x `h` snapshot, as `paint_subtree_bounds` gives one
    /// that paints nothing past its box.
    fn boxed(w: u32, h: u32) -> Rect {
        Rect::new(0.0, 0.0, w as f64, h as f64)
    }

    /// Every number here is a device (physical) pixel: the translate is the
    /// blit's and the scene's, the pixmap's extent the blit's.
    #[test]
    fn the_rect_is_the_span_the_ghost_covers() {
        let r = RinchApp::ghost_overlay_rect(
            297.0,
            501.0,
            Some(boxed(239, 40)),
            boxed(239, 40),
            900,
            700,
        )
        .unwrap();
        assert_eq!(r, Rect::new(297.0, 501.0, 536.0, 541.0));
    }

    /// Vello draws the ghost at the fractional translate: its right and
    /// bottom edges antialias into the pixels past the truncated span, and a
    /// rect cut there left a line of each edge behind at every place the
    /// ghost moved from.
    #[test]
    fn a_fractional_translate_takes_the_pixels_its_edges_reach() {
        let r = RinchApp::ghost_overlay_rect(
            297.4,
            501.6,
            Some(boxed(239, 40)),
            boxed(239, 40),
            900,
            700,
        )
        .unwrap();
        assert_eq!(r, Rect::new(297.0, 501.0, 537.0, 542.0));
    }

    /// What the subtree paints past its box (an outline, a shadow) is the
    /// ghost's too.
    #[test]
    fn what_paints_past_the_box_is_covered() {
        let bounds = Rect::new(-3.0, -2.0, 245.0, 48.0);
        let r = RinchApp::ghost_overlay_rect(297.0, 501.0, Some(boxed(239, 40)), bounds, 900, 700)
            .unwrap();
        assert_eq!(r, Rect::new(294.0, 499.0, 542.0, 549.0));
    }

    /// The software pixmap holds what paints past the box as well, so its
    /// blit starts left of and above the truncated translate (#3065).
    #[test]
    fn a_pixmap_reaching_past_the_box_is_covered_from_its_origin() {
        let (pixmap, bounds) = (
            Rect::new(-60.0, -30.0, 180.0, 90.0),
            Rect::new(-59.5, -29.5, 179.5, 89.5),
        );
        let r = RinchApp::ghost_overlay_rect(297.7, 501.0, Some(pixmap), bounds, 900, 700).unwrap();
        assert_eq!(r, Rect::new(237.0, 471.0, 478.0, 591.0));
    }

    /// A ghost whose reach is off the surface damages nothing, however far
    /// its subtree paints past its box (#3065: one that could not be
    /// bounded damaged the whole surface on every frame, off-screen too).
    #[test]
    fn a_reach_entirely_off_screen_contributes_nothing() {
        let bounds = Rect::new(-40.0, -40.0, 400.0, 300.0);
        assert!(
            RinchApp::ghost_overlay_rect(-900.0, 10.0, Some(boxed(239, 40)), bounds, 900, 700)
                .is_none()
        );
    }

    #[test]
    fn a_ghost_hanging_off_the_top_left_is_clipped_to_the_surface() {
        let r = RinchApp::ghost_overlay_rect(
            -30.0,
            -12.0,
            Some(boxed(239, 40)),
            boxed(239, 40),
            900,
            700,
        )
        .unwrap();
        assert_eq!(r, Rect::new(0.0, 0.0, 209.0, 28.0));
    }

    #[test]
    fn a_ghost_hanging_off_the_bottom_right_is_clipped_to_the_surface() {
        let r = RinchApp::ghost_overlay_rect(
            800.0,
            680.0,
            Some(boxed(239, 40)),
            boxed(239, 40),
            900,
            700,
        )
        .unwrap();
        assert_eq!(r, Rect::new(800.0, 680.0, 900.0, 700.0));
    }

    #[test]
    fn a_ghost_entirely_off_screen_contributes_nothing() {
        let off = |tx, ty, w, h| {
            RinchApp::ghost_overlay_rect(tx, ty, Some(boxed(w, h)), boxed(w, h), 900, 700)
        };
        assert!(off(-400.0, 10.0, 239, 40).is_none());
        assert!(off(10.0, 900.0, 239, 40).is_none());
        assert!(off(10.0, 10.0, 0, 40).is_none());
    }

    /// At scale 2 the snapshot pixmap and the blit offsets are already doubled,
    /// and the framebuffer is 1800x1400 — so a ghost past the 900px logical
    /// width is nowhere near the edge and must not be clipped. Reading the rect
    /// in logical pixels would truncate it here and leave half the ghost behind.
    #[test]
    fn the_rect_is_device_pixels_not_logical() {
        let r = RinchApp::ghost_overlay_rect(
            1000.0,
            800.0,
            Some(boxed(478, 80)),
            boxed(478, 80),
            1800,
            1400,
        )
        .unwrap();
        assert_eq!(r, Rect::new(1000.0, 800.0, 1478.0, 880.0));
    }

    // The ghost's old and new rects join the frame's damage in
    // `build_pixels`; `app::named_damage_tests` pins that with pixels.
}

// ── #358: an inline video is subject to the dirty-region cache ───────────────

#[cfg(all(test, software_shell))]
mod video_inline_dirty_region_tests {
    use super::*;
    use rinch_dom::paint::SurfacePixelData;
    use std::cell::Cell;
    use std::collections::{HashMap, HashSet};

    const SIZE: (u32, u32) = (800, 600);

    /// A 40×10 solid frame — 4:1 against the 2:1 video box, so `contain` fits
    /// the width and the centre pixel is unambiguously frame, not letterbox.
    fn frame(rgb: [u8; 3]) -> HashMap<String, SurfacePixelData> {
        HashMap::from([(
            "v".to_string(),
            SurfacePixelData {
                data: [rgb[0], rgb[1], rgb[2], 255].repeat(40 * 10).into(),
                width: 40,
                height: 10,
                opaque: false,
            },
        )])
    }

    const MAGENTA: [u8; 3] = [255, 0, 255];
    const CYAN: [u8; 3] = [0, 255, 255];

    fn pixel_at(app: &RinchApp, x: u32, y: u32) -> [u8; 4] {
        let p = app.skia_painter.as_ref().expect("a software painter");
        let idx = ((y * p.width() + x) * 4) as usize;
        let d = p.pixels();
        [d[idx], d[idx + 1], d[idx + 2], d[idx + 3]]
    }

    fn is(p: [u8; 4], rgb: [u8; 3]) -> bool {
        p[3] == 255
            && p[0].abs_diff(rgb[0]) < 6
            && p[1].abs_diff(rgb[1]) < 6
            && p[2].abs_diff(rgb[2]) < 6
    }

    /// A 400×200 video card at the origin, plus a small box far below it
    /// standing in for the video controls' ticking timestamp — the node that
    /// produces a *small* dirty region with the video outside it.
    ///
    /// Returns the app and the label's node id.
    fn mount() -> (RinchApp, u64) {
        let label_id: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
        let captured = label_id.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute("style", "width: 800px; height: 600px;");

            let card = scope.create_element("div");
            card.set_attribute(
                "style",
                "width: 400px; height: 200px; overflow: hidden; background-color: white;",
            );
            let video = scope.create_element("div");
            video.set_attribute(
                "style",
                "width: 100%; height: 100%; background: transparent;",
            );
            video.set_attribute("data-viewport", "v");
            video.set_attribute("data-viewport-ready", "true");
            card.append_child(&video);
            root.append_child(&card);

            let label = scope.create_element("div");
            label.set_attribute(
                "style",
                "position: absolute; left: 0px; top: 400px; width: 60px; height: 20px; \
                 background-color: rgb(0, 128, 0);",
            );
            captured.set(Some(label.node_id().0));
            root.append_child(&label);

            root
        });
        app.mount_component(SIZE.0 as f32, SIZE.1 as f32);
        let id = label_id.get().expect("label id captured at mount");
        (app, id)
    }

    /// Paint one frame with `pixels` installed, exactly the way
    /// `paint_software` does it.
    fn paint(app: &mut RinchApp, pixels: HashMap<String, SurfacePixelData>, mark_video: bool) {
        rinch_dom::paint::set_active_viewports(Some(HashSet::new()));
        app.mark_scene_dirty();
        if mark_video {
            app.mark_viewport_nodes_paint_dirty(&["v"]);
        }
        rinch_dom::paint::set_viewport_pixels(Some(pixels));
        app.build_pixels(1.0, SIZE, false);
        rinch_dom::paint::set_viewport_pixels(None);
        rinch_dom::paint::set_active_viewports(None);
    }

    /// Dirty only the label, the way a one-second timestamp tick does.
    fn dirty_the_label(app: &mut RinchApp, label: u64) {
        let doc = app.doc.as_ref().expect("document");
        let mut d = doc.borrow_mut();
        d.tree.damage.paint_dirty_nodes.push(label);
    }

    /// Baseline: the frame reaches the pixel buffer through `build_pixels` at
    /// all — inline, with no blit anywhere in sight.
    #[test]
    fn the_first_frame_paints_inline_through_build_pixels() {
        let (mut app, _) = mount();
        paint(&mut app, frame(MAGENTA), true);
        assert!(
            is(pixel_at(&app, 200, 100), MAGENTA),
            "the video frame is painted by build_pixels, got {:?}",
            pixel_at(&app, 200, 100)
        );
    }

    /// **The trap.** Inline painting puts the video under the dirty-region
    /// cache, and the video controls tick a timestamp once a second — a small
    /// dirty region with the video's box entirely outside it. Marking the
    /// viewport node at collect time is what keeps the video moving.
    #[test]
    fn a_small_dirty_region_elsewhere_does_not_freeze_the_video() {
        let (mut app, label) = mount();
        paint(&mut app, frame(MAGENTA), true);
        assert!(is(pixel_at(&app, 200, 100), MAGENTA), "first frame landed");

        dirty_the_label(&mut app, label);
        paint(&mut app, frame(CYAN), true);

        assert!(
            is(pixel_at(&app, 200, 100), CYAN),
            "the next video frame is painted even though the only other dirty \
             node is far outside the video's box (#358), got {:?}",
            pixel_at(&app, 200, 100)
        );
    }

    /// Why that marking is load-bearing rather than belt-and-braces: without
    /// it the region is the label's alone, `paint_node` prunes the video's
    /// subtree, and the previous frame stays on screen.
    ///
    /// This pins the *mechanism* the marking exists to defeat. If dirty-region
    /// caching itself ever changes shape, this is the test that should be
    /// re-read — not silently relaxed.
    #[test]
    fn without_the_marking_the_region_excludes_the_video() {
        let (mut app, label) = mount();
        paint(&mut app, frame(MAGENTA), true);

        dirty_the_label(&mut app, label);
        paint(&mut app, frame(CYAN), false);

        assert!(
            is(pixel_at(&app, 200, 100), MAGENTA),
            "unmarked, the video's box is outside the dirty region and keeps \
             the previous frame, got {:?}",
            pixel_at(&app, 200, 100)
        );
    }

    /// The marking itself: the viewport node lands in `paint_dirty_nodes`, and
    /// a name that matches nothing marks nothing.
    #[test]
    fn marking_targets_the_named_viewport_node_only() {
        let (mut app, label) = mount();
        {
            let doc = app.doc.as_ref().expect("document");
            doc.borrow_mut().tree.damage.paint_dirty_nodes.clear();
        }

        app.mark_viewport_nodes_paint_dirty(&["nobody"]);
        assert!(
            app.doc
                .as_ref()
                .unwrap()
                .borrow()
                .tree
                .damage
                .paint_dirty_nodes
                .is_empty(),
            "a name no viewport carries marks nothing"
        );

        app.mark_viewport_nodes_paint_dirty(&["v"]);
        let d = app.doc.as_ref().unwrap().borrow();
        assert_eq!(
            d.tree.damage.paint_dirty_nodes.len(),
            1,
            "exactly the one viewport node named"
        );
        assert_ne!(
            d.tree.damage.paint_dirty_nodes[0], label,
            "and it is not the label"
        );
        let region = rinch_dom::paint::compute_dirty_region(&d.tree, 1.0, 800.0, 600.0)
            .expect("a dirty region");
        assert!(
            region.x0 <= 0.0 && region.x1 >= 400.0 && region.y0 <= 0.0 && region.y1 >= 200.0,
            "the region covers the whole video box: {region:?}"
        );
    }
}

#[cfg(test)]
mod viewport_relayout_tests {
    use super::*;
    use std::cell::Cell;

    /// A 1.25x display: winit reports a 575x780 physical surface, which is a
    /// 460x624 CSS-pixel viewport.
    const PHYSICAL: (u32, u32) = (575, 780);
    const SCALE: f64 = 1.25;
    const LOGICAL: (f32, f32) = (460.0, 624.0);

    /// Mount a full-viewport element and hand back the app plus its node id.
    /// A `width/height: 100%` box resolves against the viewport, so its layout
    /// box *is* the viewport the document currently believes in.
    fn mount_at_logical() -> (RinchApp, u64) {
        let captured: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
        let captured_in = captured.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute("style", "width: 100%; height: 100%");
            captured_in.set(Some(root.node_id().0));
            root
        });
        // What the shell does at startup after #246: mount at the *logical* size.
        app.mount_component(LOGICAL.0, LOGICAL.1);
        let id = captured.get().expect("node id captured at mount");
        (app, id)
    }

    fn viewport_of(app: &RinchApp, id: u64) -> (f32, f32) {
        let doc = app.doc.as_ref().expect("document");
        let d = doc.borrow();
        let l = d.tree.get(id).expect("root node").layout;
        (l.width, l.height)
    }

    /// Mark the tree dirty the way an Effect writing to the DOM does, so the
    /// relayout branches below are actually reached (they all short-circuit on
    /// a clean tree).
    fn dirty(app: &RinchApp) {
        let doc = app.doc.as_ref().expect("document");
        let mut d = doc.borrow_mut();
        let body = d.tree.body_id;
        d.tree.invalidation.dirty_nodes.insert(body);
    }

    /// #246 review finding: the shell mounted at the logical viewport, but every
    /// relayout driven from `handle_event` was handed the **physical** surface
    /// size instead — and `window_size` is physical by contract, because
    /// `handle_event` divides it itself for `ClickContext`.
    ///
    /// So the page was laid out correctly exactly once. The first `AboutToWait`
    /// (which the runtime fires on *every* event-loop iteration) or `ReRender`
    /// after any DOM change re-resolved it at 575 CSS px, and the paint preamble
    /// then skipped its own re-resolve because that relayout had already drained
    /// the dirty set — so the frame painted the oversized layout. The three
    /// `to_logical` unit tests could not see this: they test the conversion, not
    /// which viewport reaches `resolve_layout`.
    ///
    /// Every event here is driven with the physical size, exactly as the shell
    /// passes it.
    #[test]
    fn a_relayout_after_mount_keeps_the_logical_viewport() {
        let (mut app, id) = mount_at_logical();
        assert_eq!(
            viewport_of(&app, id),
            LOGICAL,
            "mount must lay out at the logical viewport"
        );

        for event in [
            PlatformEvent::AboutToWait,
            PlatformEvent::UserEvent(UserEvent::ReRender),
        ] {
            dirty(&app);
            app.handle_event(event.clone(), PHYSICAL, SCALE);
            assert_eq!(
                viewport_of(&app, id),
                LOGICAL,
                "{event:?} re-laid the document out at the physical surface size \
                 instead of the logical viewport"
            );
        }
    }

    /// The same guarantee for the resize path: `PlatformEvent::Resized` carries
    /// the logical viewport, while `window_size` alongside it stays physical.
    #[test]
    fn a_resize_event_lays_out_at_the_logical_viewport() {
        let (mut app, id) = mount_at_logical();
        // The window grew to a 720x900 physical surface at the same 1.25x.
        let grown_physical = (720u32, 900u32);
        let (lw, lh) = rinch_platform::to_logical(grown_physical, SCALE);
        app.handle_event(
            PlatformEvent::Resized {
                width: lw,
                height: lh,
            },
            grown_physical,
            SCALE,
        );
        assert_eq!(
            viewport_of(&app, id),
            (lw as f32, lh as f32),
            "a resize must land on the logical viewport, not the 720x900 surface"
        );

        // And it must still be logical after the next relayout — the regression
        // above, but from a resized starting point.
        dirty(&app);
        app.handle_event(PlatformEvent::AboutToWait, grown_physical, SCALE);
        assert_eq!(
            viewport_of(&app, id),
            (lw as f32, lh as f32),
            "the relayout after a resize reverted to the physical surface size"
        );
    }
}

#[cfg(test)]
mod oncontextmenu_viewport_tests {
    use super::*;
    use std::cell::Cell;

    /// #300: `dispatch_oncontextmenu`'s caller used to divide `window_size` by
    /// `scale_factor` inline — unrounded and unguarded — instead of reusing
    /// [`RinchApp::layout_viewport`], so a right-click's `ClickContext`
    /// viewport could disagree with every other event's. Drive a real
    /// right-click through `handle_event` at a scale that does not divide
    /// evenly and check the `ClickContext` left behind agrees exactly with
    /// `layout_viewport`.
    #[test]
    fn oncontextmenu_click_context_viewport_matches_layout_viewport() {
        // 500 physical / 3.0 = 166.667 — a scale that does not divide evenly,
        // so the old unrounded `vw`/`vh` would visibly disagree with the
        // rounded, guarded `layout_viewport`.
        let physical = (500u32, 500u32);
        let scale = 3.0_f64;
        let (expected_w, expected_h) = RinchApp::layout_viewport(physical, scale);

        let handler_ran = Rc::new(Cell::new(false));
        let handler_ran_in = handler_ran.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute("style", "width: 100%; height: 100%");
            let handler_id = events::register_handler(Rc::new(move || {
                handler_ran_in.set(true);
            }));
            root.set_attribute("data-oncontextmenu", &handler_id.0.to_string());
            root
        });
        let (lw, lh) = rinch_platform::to_logical(physical, scale);
        app.mount_component(lw as f32, lh as f32);

        app.handle_event(
            PlatformEvent::MouseDown {
                x: 10.0,
                y: 10.0,
                button: MouseButton::Right,
            },
            physical,
            scale,
        );

        assert!(
            handler_ran.get(),
            "oncontextmenu handler must fire on right-click"
        );
        let ctx = events::get_click_context();
        assert_eq!(
            (ctx.viewport_width, ctx.viewport_height),
            (expected_w, expected_h),
            "ClickContext viewport must match RinchApp::layout_viewport, not an \
             inline, unrounded window_size/scale_factor division"
        );
    }
}

#[cfg(test)]
mod layout_notification_tests {
    use super::*;
    use std::cell::Cell;

    /// #145: a pure window resize must refresh bounds signals. `resize_layout`
    /// drains the dirty set, so the subsequent paint never reaches
    /// `resolve_and_repaint` — the resize path has to refresh the signals
    /// itself or a full-size element keeps reporting pre-resize geometry.
    #[test]
    fn resize_layout_refreshes_bounds_signals() {
        use rinch_core::reactive::{ElementBounds, Signal};

        let captured: Rc<Cell<Option<Signal<ElementBounds>>>> = Rc::new(Cell::new(None));
        let captured_in = captured.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute("style", "width: 100%; height: 100%");
            captured_in.set(Some(root.bounds_signal()));
            root
        });
        app.mount_component(800.0, 600.0);
        let bounds = captured.get().expect("bounds signal captured at mount");

        // Pure resize, no other interaction: the signal must report the new
        // viewport size.
        app.resize_layout(400, 300);
        let b = bounds.get();
        assert_eq!(
            (b.width, b.height),
            (400.0, 300.0),
            "bounds signal must track the resized viewport, got {b:?}"
        );

        // And again — a second resize keeps tracking.
        app.resize_layout(640, 480);
        let b = bounds.get();
        assert_eq!((b.width, b.height), (640.0, 480.0));
    }

    /// #1781: asking for the same node's bounds signal again from one owner
    /// hands back the same signal, which the layout still refreshes; another
    /// owner's call gets its own.
    #[test]
    fn repeated_bounds_signal_calls_share_one_signal() {
        use rinch_core::reactive::{ElementBounds, Scope, Signal};

        type Three = (
            Signal<ElementBounds>,
            Signal<ElementBounds>,
            Signal<ElementBounds>,
        );
        let captured: Rc<Cell<Option<Three>>> = Rc::new(Cell::new(None));
        let captured_in = captured.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute("style", "width: 100%; height: 100%");
            let a = root.bounds_signal();
            let b = root.bounds_signal();
            let other = Scope::new();
            let c = other.run(|| root.bounds_signal());
            std::mem::forget(other);
            captured_in.set(Some((a, b, c)));
            root
        });
        app.mount_component(800.0, 600.0);
        let (a, b, c) = captured.get().expect("captured at mount");
        assert_eq!(a.identity(), b.identity(), "one owner, one signal");
        assert_ne!(a.identity(), c.identity(), "another owner gets its own");
        app.resize_layout(420, 310);
        assert_eq!((a.get().width, a.get().height), (420.0, 310.0));
        assert_eq!((c.get().width, c.get().height), (420.0, 310.0));
    }

    /// #144: a layout-time scroll clamp must fire the container's
    /// `data-onscroll` handler — exactly once, with the clamped offset —
    /// through the deferred queue drained after layout.
    #[test]
    fn layout_scroll_clamp_fires_onscroll_handler() {
        use rinch_core::events::{ScrollCallback, ScrollEvent, register_scroll_handler};

        let fired: Rc<RefCell<Vec<f64>>> = Rc::new(RefCell::new(Vec::new()));
        let fired_in = fired.clone();
        let handler_id = register_scroll_handler(ScrollCallback::from(move |ev: ScrollEvent| {
            let top = ev.scroll_top;
            fired_in.borrow_mut().push(top);
        }));

        let nodes: Rc<RefCell<Option<(NodeHandle, NodeHandle)>>> = Rc::new(RefCell::new(None));
        let nodes_in = nodes.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let container = scope.create_element("div");
            container.set_attribute("style", "height: 100px; overflow-y: auto");
            container.set_attribute("data-onscroll", &handler_id.0.to_string());
            let content = scope.create_element("div");
            content.set_attribute("style", "height: 500px");
            container.append_child(&content);
            *nodes_in.borrow_mut() = Some((container.clone(), content));
            container
        });
        app.mount_component(800.0, 600.0);
        let (container, content) = nodes.borrow().clone().expect("nodes captured at mount");

        // Scroll to max (500 content - 100 visible = 400): the write's own
        // event fires once, and a valid offset adds no clamp event.
        if let Some(doc) = &app.doc {
            doc.borrow_mut().set_scroll_top(container.node_id(), 400.0);
        }
        app.resolve_and_repaint(800.0, 600.0);
        assert_eq!(
            *fired.borrow(),
            vec![400.0],
            "the write's event, and no clamp event while the offset is valid"
        );

        // Shrink the content: layout clamps 400 → 150 and must notify once.
        content.set_attribute("style", "height: 250px");
        app.resolve_and_repaint(800.0, 600.0);
        assert_eq!(*fired.borrow(), vec![400.0, 150.0]);

        // Settled — a further frame must not re-fire.
        app.resolve_and_repaint(800.0, 600.0);
        assert_eq!(
            fired.borrow().len(),
            2,
            "clamp event must fire exactly once"
        );
    }
}

#[cfg(test)]
mod tab_focus_tests {
    use super::*;
    use rinch_core::events::{InputCallback, register_input_handler};
    use std::cell::Cell;

    /// Mount an `<input>` followed by a `tabindex="0"` div carrying a live
    /// click handler. Returns the app, both node ids, and the click counter.
    fn mount_input_and_div() -> (RinchApp, u64, u64, Rc<Cell<usize>>) {
        let clicks: Rc<Cell<usize>> = Rc::new(Cell::new(0));
        let clicks_in = clicks.clone();
        let oninput_id = register_input_handler(InputCallback::new(|_| {}));
        let ids: Rc<Cell<Option<(u64, u64)>>> = Rc::new(Cell::new(None));
        let ids_in = ids.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            let input = scope.create_element("input");
            input.set_attribute("style", "width: 200px; height: 30px");
            input.set_attribute("data-oninput", &oninput_id.0.to_string());
            let div = scope.create_element("div");
            div.set_attribute("style", "width: 200px; height: 40px");
            div.set_attribute("tabindex", "0");
            let rid = scope.register_handler({
                let clicks = clicks_in.clone();
                move || clicks.set(clicks.get() + 1)
            });
            div.set_attribute("data-rid", &rid.0.to_string());
            root.append_child(&input);
            root.append_child(&div);
            ids_in.set(Some((input.node_id().0, div.node_id().0)));
            root
        });
        app.mount_component(800.0, 600.0);
        app.resolve_and_repaint(800.0, 600.0);
        let (input_id, div_id) = ids.get().expect("node ids captured at mount");
        (app, input_id, div_id, clicks)
    }

    fn key(app: &mut RinchApp, key: KeyCode, text: Option<&str>, shift: bool) {
        app.handle_event(
            PlatformEvent::KeyDown {
                key,
                logical_key: None,
                text: text.map(str::to_string),
                modifiers: Modifiers {
                    shift,
                    ..Default::default()
                },
                repeat: KeyRepeat::Unknown,
            },
            (800, 600),
            1.0,
        );
    }

    fn click(app: &mut RinchApp, x: f32, y: f32) {
        app.handle_event(
            PlatformEvent::MouseDown {
                x,
                y,
                button: MouseButton::Left,
            },
            (800, 600),
            1.0,
        );
        app.handle_event(
            PlatformEvent::MouseUp {
                x,
                y,
                button: MouseButton::Left,
            },
            (800, 600),
            1.0,
        );
    }

    /// `(is_focused, is_focus_visible)` for a node.
    fn focus_bits(app: &RinchApp, id: u64) -> (bool, bool) {
        let d = app.doc.as_ref().unwrap().borrow();
        let n = d.tree.get(id).unwrap();
        (n.is_focused, n.is_focus_visible)
    }

    fn abs_center(app: &RinchApp, id: u64) -> (f32, f32) {
        let d = app.doc.as_ref().unwrap().borrow();
        // The same walk the click/hit paths use (scroll offsets included), so
        // these clicks stay on target if a fixture ever gains a scroller.
        let (ax, ay, ax_w, ay_h) = painted_element_box(&d.tree, id);
        (ax + ax_w / 2.0, ay + ay_h / 2.0)
    }

    /// #228, the trap itself: Tab must advance past a `tabindex="0"` node in
    /// both directions, tearing each owner down as it goes. Before the fix the
    /// second Tab recomputed the same target forever while the input kept
    /// focus, keys, and IME.
    #[test]
    fn tab_advances_past_a_tabindex_node() {
        let (mut app, input_id, div_id, _clicks) = mount_input_and_div();

        key(&mut app, KeyCode::Tab, None, false);
        assert_eq!(
            app.focused_input_node_id,
            Some(input_id),
            "first Tab focuses the input"
        );

        key(&mut app, KeyCode::Tab, None, false);
        assert_eq!(
            app.focus_target,
            FocusTarget::Node(div_id),
            "second Tab must move to the tabindex div (pre-#228 it stuck on the input)"
        );
        assert_eq!(
            app.focused_input_node_id, None,
            "the input's focus state is torn down"
        );
        assert_eq!(focus_bits(&app, input_id), (false, false));
        assert_eq!(
            focus_bits(&app, div_id),
            (true, true),
            "the div holds :focus and :focus-visible"
        );

        key(&mut app, KeyCode::Tab, None, false);
        assert_eq!(
            app.focused_input_node_id,
            Some(input_id),
            "third Tab wraps back to the input — the Node teardown ran"
        );
        assert_eq!(focus_bits(&app, div_id), (false, false));
        assert_eq!(focus_bits(&app, input_id), (true, true));

        key(&mut app, KeyCode::Tab, None, true);
        assert_eq!(
            app.focus_target,
            FocusTarget::Node(div_id),
            "Shift+Tab moves backwards onto the div"
        );
    }

    /// Enter and Space on a keyboard-focused generic node each dispatch its
    /// click handler exactly once.
    #[test]
    fn enter_and_space_activate_the_focused_node() {
        let (mut app, _input_id, div_id, clicks) = mount_input_and_div();
        key(&mut app, KeyCode::Tab, None, false);
        key(&mut app, KeyCode::Tab, None, false);
        assert_eq!(app.focus_target, FocusTarget::Node(div_id));

        key(&mut app, KeyCode::Enter, None, false);
        assert_eq!(clicks.get(), 1, "Enter dispatches the click handler once");

        key(&mut app, KeyCode::Space, Some(" "), false);
        assert_eq!(clicks.get(), 2, "Space dispatches the click handler once");
    }

    /// The fallback path, for a backend that answers [`KeyRepeat::Unknown`]:
    /// with no flag on the press, activation latches until the matching KeyUp
    /// — one physical press, one activation (a held Space on the web activates
    /// exactly once). A backend that *does* answer is believed instead; see
    /// `key_repeat_tests` (issue #463).
    #[test]
    fn held_key_activates_once_per_physical_press() {
        let (mut app, _input_id, div_id, clicks) = mount_input_and_div();
        key(&mut app, KeyCode::Tab, None, false);
        key(&mut app, KeyCode::Tab, None, false);
        assert_eq!(app.focus_target, FocusTarget::Node(div_id));

        key(&mut app, KeyCode::Enter, None, false);
        key(&mut app, KeyCode::Enter, None, false); // OS auto-repeat
        key(&mut app, KeyCode::Enter, None, false); // OS auto-repeat
        assert_eq!(clicks.get(), 1, "auto-repeat must not re-activate");

        app.handle_event(
            PlatformEvent::KeyUp {
                key: KeyCode::Enter,
                logical_key: None,
                modifiers: Modifiers::default(),
            },
            (800, 600),
            1.0,
        );
        key(&mut app, KeyCode::Enter, None, false);
        assert_eq!(clicks.get(), 2, "a fresh press after KeyUp activates again");
    }

    /// A mousedown outside the focused node releases the arbiter claim right
    /// away — even for presses that never reach `handle_click` (empty space,
    /// draggables, scrollbars) — so an invisible claim can't keep swallowing
    /// Enter.
    #[test]
    fn mousedown_outside_releases_the_node_claim() {
        let (mut app, _input_id, div_id, clicks) = mount_input_and_div();
        key(&mut app, KeyCode::Tab, None, false);
        key(&mut app, KeyCode::Tab, None, false);
        assert_eq!(app.focus_target, FocusTarget::Node(div_id));

        // Far below the content: hits empty space (or at most the root), not
        // the div's subtree.
        click(&mut app, 700.0, 500.0);
        assert_eq!(
            app.focus_target,
            FocusTarget::None,
            "an outside press must release the Node claim"
        );
        key(&mut app, KeyCode::Enter, None, false);
        assert_eq!(clicks.get(), 0, "the blurred node must not activate");
    }

    /// A focused node with no live `data-rid` in its ancestor chain: Enter is
    /// a quiet no-op (no panic) and Tab keeps moving.
    #[test]
    fn node_without_handler_neither_panics_nor_swallows_tab() {
        let ids: Rc<Cell<Option<(u64, u64)>>> = Rc::new(Cell::new(None));
        let ids_in = ids.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            let a = scope.create_element("div");
            a.set_attribute("style", "width: 100px; height: 40px");
            a.set_attribute("tabindex", "0");
            let b = scope.create_element("div");
            b.set_attribute("style", "width: 100px; height: 40px");
            b.set_attribute("tabindex", "0");
            root.append_child(&a);
            root.append_child(&b);
            ids_in.set(Some((a.node_id().0, b.node_id().0)));
            root
        });
        app.mount_component(800.0, 600.0);
        app.resolve_and_repaint(800.0, 600.0);
        let (a_id, b_id) = ids.get().unwrap();

        key(&mut app, KeyCode::Tab, None, false);
        assert_eq!(app.focus_target, FocusTarget::Node(a_id));
        key(&mut app, KeyCode::Enter, None, false);
        assert_eq!(
            app.focus_target,
            FocusTarget::Node(a_id),
            "Enter is a no-op"
        );
        key(&mut app, KeyCode::Tab, None, false);
        assert_eq!(
            app.focus_target,
            FocusTarget::Node(b_id),
            "Tab still advances"
        );
    }

    /// Pointer interaction drops the keyboard focus ring; a click inside the
    /// focused node keeps its focus (and still dispatches the click handler).
    ///
    /// RE-RATIFIED for #147 (maintainer decision 2, 2026-08-27). The
    /// assertions are unchanged but their reason is not: this row was the
    /// other half of #239's "a pointer press only ever *releases* a Node
    /// claim" split — a press inside the focused node was the one case that
    /// kept it. Now a press claims the nearest focusable ancestor outright, so
    /// "keeps focus" here is a re-press onto the node that already owns the
    /// claim rather than an exemption from a release. `:focus-visible` still
    /// drops, because that is about the input modality, not the claim.
    #[test]
    fn pointer_click_clears_the_ring_but_keeps_focus() {
        let (mut app, _input_id, div_id, clicks) = mount_input_and_div();
        key(&mut app, KeyCode::Tab, None, false);
        key(&mut app, KeyCode::Tab, None, false);
        assert_eq!(focus_bits(&app, div_id), (true, true));

        let (cx, cy) = abs_center(&app, div_id);
        click(&mut app, cx, cy);
        assert_eq!(
            app.focus_target,
            FocusTarget::Node(div_id),
            "a click inside the focused node keeps its focus"
        );
        assert_eq!(
            focus_bits(&app, div_id),
            (true, false),
            "pointer interaction clears :focus-visible but not :focus"
        );
        assert_eq!(clicks.get(), 1, "the click itself still dispatches");
    }

    /// The behaviour change #147 decision 2 buys, pinned: a click-focused div
    /// **consumes** Enter/Space.
    ///
    /// Before the mousedown claim a pointer click left the arbiter at `None`,
    /// so Enter missed the `FocusTarget::Node` activation guard and fell
    /// through to `handle_enter` (the input commit / submit path). Now the
    /// click owns the keyboard and Enter activates the node — the same key,
    /// routed somewhere else.
    #[test]
    fn a_click_focused_node_consumes_enter_instead_of_falling_through() {
        let (mut app, _input_id, div_id, clicks) = mount_input_and_div();

        let (cx, cy) = abs_center(&app, div_id);
        click(&mut app, cx, cy);
        assert_eq!(
            app.focus_target,
            FocusTarget::Node(div_id),
            "the press claims the keyboard"
        );
        assert_eq!(clicks.get(), 1, "the click itself dispatched");

        key(&mut app, KeyCode::Enter, None, false);
        assert_eq!(
            clicks.get(),
            2,
            "Enter now activates the click-focused node (pre-#147 it fell \
             through to handle_enter and the node never saw it)"
        );
    }

    /// A press on a **disabled** focusable claims nothing — the same rule that
    /// keeps it out of the Tab order, applied to the pointer.
    #[test]
    fn a_press_on_a_disabled_node_claims_nothing() {
        let id: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
        let id_in = id.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            let d = scope.create_element("div");
            d.set_attribute("style", "width: 200px; height: 40px");
            d.set_attribute("tabindex", "0");
            // The spelling every in-tree writer actually uses (issue #147's
            // free row): a bare boolean attribute, not the literal "true".
            d.set_attribute("data-disabled", "");
            root.append_child(&d);
            id_in.set(Some(d.node_id().0));
            root
        });
        app.mount_component(800.0, 600.0);
        app.resolve_and_repaint(800.0, 600.0);
        let d_id = id.get().unwrap();

        let (cx, cy) = abs_center(&app, d_id);
        click(&mut app, cx, cy);
        assert_eq!(
            app.focus_target,
            FocusTarget::None,
            "a disabled node takes no focus from a pointer press"
        );
    }

    /// `request_focus` / `NodeHandle::focus()` on a tabindex node takes Node
    /// focus (it was a silent no-op before #228). Programmatic focus is not
    /// keyboard-driven, so no focus ring.
    #[test]
    fn request_focus_takes_node_focus_programmatically() {
        let (mut app, _input_id, div_id, _clicks) = mount_input_and_div();
        app.try_focus_input(div_id);
        assert_eq!(app.focus_target, FocusTarget::Node(div_id));
        assert_eq!(focus_bits(&app, div_id), (true, false));
    }

    /// Tab after a pointer click anchors at the clicked position: the click
    /// focuses the deepest hit element, and Tab resolves upward to its nearest
    /// focusable ancestor rather than restarting from the top.
    #[test]
    fn tab_after_click_anchors_at_the_clicked_position() {
        let oninput_id = register_input_handler(InputCallback::new(|_| {}));
        let ids: Rc<Cell<Option<(u64, u64)>>> = Rc::new(Cell::new(None));
        let ids_in = ids.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            let input = scope.create_element("input");
            input.set_attribute("style", "width: 200px; height: 30px");
            input.set_attribute("data-oninput", &oninput_id.0.to_string());
            let mid = scope.create_element("div");
            mid.set_attribute("style", "width: 200px; height: 40px");
            mid.set_attribute("tabindex", "0");
            let last = scope.create_element("div");
            last.set_attribute("style", "width: 200px; height: 40px");
            last.set_attribute("tabindex", "0");
            root.append_child(&input);
            root.append_child(&mid);
            root.append_child(&last);
            ids_in.set(Some((mid.node_id().0, last.node_id().0)));
            root
        });
        app.mount_component(800.0, 600.0);
        app.resolve_and_repaint(800.0, 600.0);
        let (mid_id, last_id) = ids.get().unwrap();

        let (cx, cy) = abs_center(&app, mid_id);
        click(&mut app, cx, cy);
        // RE-RATIFIED for #147 (maintainer decision 2, 2026-08-27). This row
        // asserted `FocusTarget::None` — "a pointer click does not claim
        // arbiter Node focus" — as the intended #228/#239 split. That decision
        // was deliberately **reversed**: a mousedown now claims the nearest
        // focusable ancestor, matching the web, because without it a
        // click-focused custom control has dead Enter/Space and a registered
        // focus target hears nothing until it is reached by Tab — the reported
        // defect. Tab anchoring, what this test is actually about, is unchanged
        // either way.
        assert_eq!(
            app.focus_target,
            FocusTarget::Node(mid_id),
            "a pointer click claims arbiter Node focus (#147 decision 2)"
        );

        key(&mut app, KeyCode::Tab, None, false);
        assert_eq!(
            app.focus_target,
            FocusTarget::Node(last_id),
            "Tab continues from the clicked node, not from the top"
        );
    }

    /// `data-disabled` / `tabindex="-1"` remove only the node from the Tab
    /// order, not its subtree (web semantics).
    ///
    /// Both spellings of the boolean attribute count (issue #147's free row):
    /// the probe used to demand the literal `"true"`, which **nothing in the
    /// tree ever writes** — the one in-tree writer (`select_widget.rs`, for a
    /// disabled `<option>`) writes `""` — so every disabled control stayed
    /// tabbable and only this test's own fixture was ever caught.
    #[test]
    fn disabled_and_negative_tabindex_skip_only_the_node() {
        let ids: Rc<Cell<Option<[u64; 5]>>> = Rc::new(Cell::new(None));
        let ids_in = ids.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            let disabled_wrap = scope.create_element("div");
            disabled_wrap.set_attribute("style", "width: 200px; height: 60px");
            disabled_wrap.set_attribute("tabindex", "0");
            disabled_wrap.set_attribute("data-disabled", "true");
            let child_a = scope.create_element("div");
            child_a.set_attribute("style", "width: 100px; height: 40px");
            child_a.set_attribute("tabindex", "0");
            disabled_wrap.append_child(&child_a);
            let neg_wrap = scope.create_element("div");
            neg_wrap.set_attribute("style", "width: 200px; height: 60px");
            neg_wrap.set_attribute("tabindex", "-1");
            let child_b = scope.create_element("div");
            child_b.set_attribute("style", "width: 100px; height: 40px");
            child_b.set_attribute("tabindex", "0");
            neg_wrap.append_child(&child_b);
            // The spelling in-tree writers actually produce.
            let bare_disabled = scope.create_element("div");
            bare_disabled.set_attribute("style", "width: 200px; height: 40px");
            bare_disabled.set_attribute("tabindex", "0");
            bare_disabled.set_attribute("data-disabled", "");
            root.append_child(&disabled_wrap);
            root.append_child(&neg_wrap);
            root.append_child(&bare_disabled);
            ids_in.set(Some([
                disabled_wrap.node_id().0,
                child_a.node_id().0,
                neg_wrap.node_id().0,
                child_b.node_id().0,
                bare_disabled.node_id().0,
            ]));
            root
        });
        app.mount_component(800.0, 600.0);
        app.resolve_and_repaint(800.0, 600.0);
        let [disabled_wrap, child_a, neg_wrap, child_b, bare_disabled] = ids.get().unwrap();

        let focusable = app.collect_focusable_nodes();
        assert!(
            !focusable.contains(&disabled_wrap),
            "a disabled node is not tabbable"
        );
        assert!(
            !focusable.contains(&bare_disabled),
            "`data-disabled=\"\"` is a boolean attribute, and disables too \
             (the probe used to demand the literal \"true\" and matched nothing)"
        );
        assert!(
            !focusable.contains(&neg_wrap),
            "a tabindex=\"-1\" node is not tabbable"
        );
        assert!(
            focusable.contains(&child_a),
            "children of a disabled node stay tabbable"
        );
        assert!(
            focusable.contains(&child_b),
            "children of a tabindex=\"-1\" node stay tabbable"
        );
    }
}

#[cfg(test)]
mod hidden_box_hit_tests {
    //! #543 — a closed overlay must not answer clicks.
    //!
    //! The visible half of #543 is a menu that stays drawn. The half its own
    //! text denies — *"the closed menu takes no clicks"* — is that the ghost is
    //! **interactive**. Measured in `ui-zoo-desktop`: close the Dropdown Menu by
    //! picking *Edit*, then click where *Duplicate* was, and the app's selection
    //! changes to *Duplicate*. A `display: none` menu dispatched a click.
    //!
    //! `hit_test_node` tests `visibility: hidden` and the node's
    //! `layout.width`/`height`; it has no `display: none` test and does not need
    //! one, because Taffy lays a hidden subtree out at `0x0` — every box in it
    //! fails the point-in-bounds test. That stops being true when the subtree is
    //! taken out of Taffy and keeps the boxes it had while visible.
    //!
    //! **The descendant is the case that bites**, and it is why zeroing the
    //! hidden node alone is not enough: `check_children` is
    //! `!clips_overflow() || point_in_bounds`, so a non-clipping panel with a
    //! zero box is still descended into, and a child that kept its box still
    //! answers. The click that proved this ran an *item's* handler, not the
    //! panel's.

    use super::*;
    use std::cell::Cell;

    const VIEWPORT: (f32, f32) = (800.0, 600.0);

    fn tap(app: &mut RinchApp, x: f32, y: f32) {
        app.handle_event(
            PlatformEvent::MouseDown {
                x,
                y,
                button: MouseButton::Left,
            },
            (800, 600),
            1.0,
        );
        app.handle_event(
            PlatformEvent::MouseUp {
                x,
                y,
                button: MouseButton::Left,
            },
            (800, 600),
            1.0,
        );
    }

    /// A click inside a hidden overlay's former box runs nothing.
    #[test]
    fn a_hidden_overlays_former_box_takes_no_clicks() {
        let clicks: Rc<Cell<usize>> = Rc::new(Cell::new(0));
        let panel_id: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
        let item_id: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));

        let clicks_in = clicks.clone();
        let panel_in = panel_id.clone();
        let item_in = item_id.clone();

        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            // The line box is declared, not inherited from whatever fonts the
            // machine has. Nothing here asserts a `y` — the tap point is derived
            // from `painted_element_box` — so this cannot fail the way
            // `display_none_ghost_tests` did on CI; it is declared anyway so the
            // two halves of this fixture are the same shape, and so that a later
            // assertion added here starts on solid ground.
            root.set_attribute(
                "style",
                "position: relative; font-size: 16px; line-height: 20px;",
            );

            // The inline sibling is the whole axis: it makes `root` an IFC root,
            // which is what detaches the hidden panel from Taffy. Without it the
            // panel stays attached and Taffy zeroes it, and none of this happens
            // — see `display_none_ghost_tests`' control.
            let sp = scope.create_element("span");
            let t = scope.create_text("x");
            sp.append_child(&t);
            root.append_child(&sp);

            let panel = scope.create_element("div");
            panel.set_attribute(
                "style",
                "position: absolute; top: 100%; left: 0; width: 160px; display: block;",
            );
            panel_in.set(Some(panel.node_id().0));

            let item = scope.create_element("div");
            item.set_attribute("style", "height: 42px;");
            let cb = clicks_in.clone();
            let rid = scope.register_handler(move || cb.set(cb.get() + 1));
            item.set_attribute("data-rid", &rid.0.to_string());
            item_in.set(Some(item.node_id().0));

            panel.append_child(&item);
            root.append_child(&panel);
            root
        });
        app.mount_component(VIEWPORT.0, VIEWPORT.1);
        app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);

        let panel = panel_id.get().expect("panel id");
        let item = item_id.get().expect("item id");

        let (ix, iy, iw, ih) = {
            let doc = app.doc.as_ref().unwrap();
            let d = doc.borrow();
            painted_element_box(&d.tree, item)
        };
        assert!(
            iw > 0.0 && ih > 0.0,
            "precondition: the item has a box to aim at, got {iw}x{ih}"
        );
        let (x, y) = (ix + iw / 2.0, iy + ih / 2.0);

        tap(&mut app, x, y);
        assert_eq!(
            clicks.get(),
            1,
            "precondition: while the overlay is open the click runs its handler"
        );

        // Close it — the write the component makes.
        {
            let doc = app.doc.as_ref().unwrap();
            let mut d = doc.borrow_mut();
            d.set_style(rinch_core::dom::NodeId(panel), "display", "none");
        }
        app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);
        app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);

        tap(&mut app, x, y);
        assert_eq!(
            clicks.get(),
            1,
            "a `display: none` overlay generates no box, so the same click must \
             now run nothing — a second count is the ghost answering, which is \
             what `ui-zoo-desktop` does today (#543)"
        );
    }
}

#[cfg(test)]
mod popup_backdrop_hit_tests {
    //! A dropdown menu's items answer the tap that lands on them.
    //!
    //! `DropdownMenu` is two boxes over the page: the panel, and an invisible
    //! backdrop that catches the clicks that miss it. Which of the two a tap
    //! resolves to is decided by [`rinch_dom::stacking`], and the panel is only
    //! above the backdrop while the two are in the *same* stacking context.
    //!
    //! They used not to be. Rinch **used to hoist** a `position: fixed` box all
    //! the way to the body so it escaped every ancestor clip, and an overflow
    //! clip *was* a stacking context here, so it escaped every ancestor stacking
    //! context with it: a fixed backdrop then outranked every non-fixed box on
    //! the page whatever the z-indexes said, panel included. That is why #317
    //! respelled the backdrop `absolute`. (#545 ended the hoist-to-body half
    //! too: a fixed box now stops at its nearest ancestor stacking context.)
    //!
    //! **#324 stage B ended that.** `overflow` creates no stacking context, so
    //! the backdrop's `99` and the panel's `100` meet in one sequence and `100`
    //! wins — under **either** spelling, which
    //! `the_absolute_spelling_orders_correctly_too` is here to keep true. Stage
    //! C then took the backdrop back to `fixed`, because ordering was never the
    //! only thing at stake: an absolute backdrop is clipped by whatever clips
    //! the panel, so "outside the menu" shrank to "inside the panel's scroll
    //! container". The last four tests are that difference, measured.
    //!
    //! These tests mount the real component under its real stylesheet, behind
    //! an `overflow: hidden` root — the shape of every app that has a scroll
    //! container or a fixed-height shell — and tap it.

    use super::*;
    use std::cell::Cell;

    use rinch_components::{
        DropdownMenu, DropdownMenuDropdown, DropdownMenuItem, DropdownMenuTarget,
    };
    use rinch_core::{Callback, Component};

    const VIEWPORT: (f32, f32) = (800.0, 600.0);

    struct Menu {
        app: RinchApp,
        /// The first item's node id, so a tap can be aimed at where it is.
        item: u64,
        /// The clipping shell's node id, so a test can prove a sample point is
        /// outside it rather than assert it from the style string.
        shell: u64,
        /// The chrome bar's node id, when the fixture mounts one.
        chrome: Option<u64>,
        /// How many times the item's own `onclick` ran.
        item_clicks: Rc<Cell<usize>>,
        /// How many times the menu asked to be closed — by the backdrop, or by
        /// the item through `close_on_item_click`.
        closes: Rc<Cell<usize>>,
        /// How many times the app's own chrome took a click, when the fixture
        /// mounts any. Distinguishes "the chrome won the hit test" from "the
        /// tap reached no handler at all", which look the same from `closes`.
        chrome_clicks: Rc<Cell<usize>>,
    }

    /// What to mount around the menu.
    #[derive(Clone, Copy)]
    struct Fixture {
        /// The clipping ancestor's inline style.
        shell: &'static str,
        /// A bar the app draws over its own content — a custom titlebar — as a
        /// sibling of the shell, carrying its own click handler. `None` for an
        /// app with no chrome of its own.
        chrome: Option<&'static str>,
        /// An inline `style` written onto the backdrop after the component has
        /// built it, so a test can spell the backdrop's `position` itself
        /// instead of taking the stylesheet's.
        backdrop: Option<&'static str>,
    }

    impl Default for Fixture {
        fn default() -> Self {
            Self {
                shell: SHELL_FULL,
                chrome: None,
                backdrop: None,
            }
        }
    }

    /// Mount an open `DropdownMenu` inside an `overflow: hidden` root.
    ///
    /// The construction order is the one `rsx!` uses and the one the component
    /// documents: the props are built first (their `Default` publishes the
    /// close signal on a thread-local), then the item children render and pick
    /// it up, then the menu itself renders. Building it by hand rather than
    /// through `rsx!` is what lets the test hold the item's node id.
    ///
    /// `backdrop_override` is an inline `style` written onto the backdrop after
    /// the component has built it, so one test can put the old
    /// `position: fixed` spelling back and show what it did.
    ///
    /// **One item, deliberately, and a second would not buy what it looks like
    /// it buys.** The usual cardinality-1 worry — that "ran the item under the
    /// pointer" and "ran the panel's first child" are the same sentence — does
    /// not apply, because no test here names item *indexing*; they name which
    /// of the backdrop, the panel and the chrome answers a tap. Adding a decoy
    /// item was tried and reverted: measured, the panel comes out
    /// `display: block` with **zero height** and lays both children at the same
    /// origin, so their boxes nest (`(0,36,90,58)` inside `(0,36,149,58)`) and
    /// a "the decoy must not run" assertion would hold by geometry whatever the
    /// dispatcher did. Give the items disjoint boxes first if you ever want
    /// that assertion. (The panel losing its stylesheet `display: flex` is the
    /// same whole-`style`-attribute rewrite #543 is filed for.)
    fn mount(backdrop_override: Option<&'static str>) -> Menu {
        mount_fixture(Fixture {
            backdrop: backdrop_override,
            ..Default::default()
        })
    }

    /// A clipping shell that fills the viewport — the common case, and the one
    /// where "outside the shell" is not a place a click can land.
    const SHELL_FULL: &str = "position: relative; overflow: hidden; width: 800px; height: 600px";

    /// A clipping shell that does **not** fill the viewport: a sidebar, a table
    /// cell, a panel. Here "outside the popup's clipping ancestor" is somewhere
    /// a real click goes, which is the whole of what #317 gave up.
    const SHELL_SMALL: &str = "position: relative; overflow: hidden; width: 400px; height: 300px";

    /// #317's spelling of the backdrop, written back over the shipped one.
    const ABSOLUTE_BACKDROP: &str = "display: block; position: absolute; \
         top: -100vh; right: -100vw; bottom: -100vh; left: -100vw; z-index: 99";

    /// An app's own chrome: a `position: fixed` titlebar across the top, with
    /// no `z-index` of its own — which is what a hand-rolled one usually has.
    const CHROME_BAR: &str =
        "position: fixed; top: 0; left: 0; right: 0; height: 36px; background: #222";

    /// The content shell under that chrome. It starts below the bar, so the
    /// bar's strip is somewhere a click can land that the shell does not cover.
    const SHELL_BELOW_CHROME: &str =
        "position: relative; overflow: hidden; margin-top: 36px; width: 800px; height: 564px";

    fn mount_fixture(fixture: Fixture) -> Menu {
        let item_clicks: Rc<Cell<usize>> = Rc::new(Cell::new(0));
        let closes: Rc<Cell<usize>> = Rc::new(Cell::new(0));
        let chrome_clicks: Rc<Cell<usize>> = Rc::new(Cell::new(0));
        let item_id: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
        let shell_id: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
        let chrome_id: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));

        let clicks_in = item_clicks.clone();
        let closes_in = closes.clone();
        let chrome_in = chrome_clicks.clone();
        let item_id_in = item_id.clone();
        let shell_id_in = shell_id.clone();
        let chrome_id_in = chrome_id.clone();

        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            // The app shell: a clipping box between the menu and the body,
            // which is what every scroll container and most app roots are.
            let shell = scope.create_element("div");
            shell.set_attribute("style", fixture.shell);
            shell_id_in.set(Some(shell.node_id().0));

            let closes_cb = closes_in.clone();
            let props = DropdownMenu {
                opened: true,
                on_close: Some(Callback::new(move || closes_cb.set(closes_cb.get() + 1))),
                ..Default::default()
            };

            let trigger = scope.create_element("div");
            trigger.set_attribute("style", "width: 120px; height: 32px");
            let target = DropdownMenuTarget.render(scope, &[trigger]);

            let clicks_cb = clicks_in.clone();
            let label = scope.create_text("Edit lyrics / chords…");
            let item = DropdownMenuItem {
                onclick: Some(Callback::new(move || clicks_cb.set(clicks_cb.get() + 1))),
                ..Default::default()
            }
            .render(scope, &[label]);
            item_id_in.set(Some(item.node_id().0));

            let dropdown = DropdownMenuDropdown.render(scope, &[item]);
            let menu = props.render(scope, &[target, dropdown]);

            shell.append_child(&menu);

            let Some(chrome_style) = fixture.chrome else {
                return shell;
            };
            // With chrome the app has a root of its own — a plain, static,
            // non-clipping box — holding the bar and the shell.
            let root = scope.create_element("div");
            let bar = scope.create_element("div");
            bar.set_attribute("style", chrome_style);
            chrome_id_in.set(Some(bar.node_id().0));
            let chrome_cb = chrome_in.clone();
            let rid = scope.register_handler(move || chrome_cb.set(chrome_cb.get() + 1));
            bar.set_attribute("data-rid", &rid.0.to_string());
            root.append_child(&bar);
            root.append_child(&shell);
            root
        });

        app.mount_component(VIEWPORT.0, VIEWPORT.1);

        // The component's own stylesheet, not a copy of it: this is what makes
        // the test bite when the backdrop's `position` changes.
        {
            let doc = app.doc.as_ref().unwrap();
            let mut d = doc.borrow_mut();
            d.load_css(&rinch_components::generate_component_css());
            d.recompute_all_styles_full();
        }
        app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);

        if let Some(style) = fixture.backdrop {
            let backdrop = find_backdrop(&app);
            {
                let doc = app.doc.as_ref().unwrap();
                let mut d = doc.borrow_mut();
                d.set_attribute(rinch_core::dom::NodeId(backdrop), "style", style);
                d.recompute_all_styles_full();
            }
            app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);
        }

        Menu {
            item: item_id
                .get()
                .expect("the item's node id, captured at mount"),
            shell: shell_id
                .get()
                .expect("the shell's node id, captured at mount"),
            chrome: chrome_id.get(),
            app,
            item_clicks,
            closes,
            chrome_clicks,
        }
    }

    /// A node's painted border box as `(x0, y0, x1, y1)`, in the same logical
    /// pixels [`tap`] takes.
    fn box_of(app: &RinchApp, node_id: u64) -> (f32, f32, f32, f32) {
        let doc = app.doc.as_ref().unwrap();
        let d = doc.borrow();
        let (x, y, w, h) = painted_element_box(&d.tree, node_id);
        (x, y, x + w, y + h)
    }

    fn covers(b: (f32, f32, f32, f32), x: f32, y: f32) -> bool {
        x >= b.0 && x < b.2 && y >= b.1 && y < b.3
    }

    /// The one node carrying `class`. The components append their backdrop
    /// last, but finding it by class says what is meant rather than relying on
    /// that.
    ///
    /// Iterated with `Slab::iter`, not `0..nodes.len()`: a slab's `len()` is
    /// its *occupied* count, not one past its highest index, so the moment
    /// anything in the tree is freed the backdrop can live past the end of
    /// that range and this would fail blaming the component.
    fn find_by_class(app: &RinchApp, class: &str) -> u64 {
        let doc = app.doc.as_ref().unwrap();
        let d = doc.borrow();
        d.tree
            .nodes
            .iter()
            .find(|(_, n)| {
                n.attributes()
                    .get("class")
                    .is_some_and(|c| c.contains(class))
            })
            .map(|(id, _)| id)
            .unwrap_or_else(|| panic!("no node carries the class {class}"))
    }

    fn find_backdrop(app: &RinchApp) -> u64 {
        find_by_class(app, "rinch-dropdown-menu__backdrop")
    }

    fn centre(app: &RinchApp, node_id: u64) -> (f32, f32) {
        let doc = app.doc.as_ref().unwrap();
        let d = doc.borrow();
        let n = d.tree.get(node_id).expect("node still in the tree");
        let (x, y, x_w, y_h) = painted_element_box(&d.tree, node_id);
        assert!(
            n.layout.width > 0.0 && n.layout.height > 0.0,
            "node {node_id} has no box to aim at: {:?}",
            n.layout
        );
        (x + x_w / 2.0, y + y_h / 2.0)
    }

    /// One tap, spelled the way Android spells it: `TouchGesture` resolves a
    /// still finger's lift into a `MouseDown` and a `MouseUp` pushed into the
    /// *same* event batch, with nothing in between. On the desktop the two are
    /// separated by however long the button was held; here they are not, and a
    /// dismissal armed on one of them would beat an activation armed on the
    /// other.
    fn tap(app: &mut RinchApp, x: f32, y: f32) {
        app.handle_event(
            PlatformEvent::MouseDown {
                x,
                y,
                button: MouseButton::Left,
            },
            (800, 600),
            1.0,
        );
        app.handle_event(
            PlatformEvent::MouseUp {
                x,
                y,
                button: MouseButton::Left,
            },
            (800, 600),
            1.0,
        );
    }

    /// The fault this module exists for: a tap on a menu item runs the item.
    ///
    /// It used to close the menu and do nothing else, on Android and on the
    /// desktop alike — the backdrop was above the panel, so the tap never
    /// reached the item at all and what fired was the dismissal.
    #[test]
    fn a_tap_on_a_menu_item_runs_the_item_and_not_the_dismissal() {
        let mut menu = mount(None);
        let (x, y) = centre(&menu.app, menu.item);

        tap(&mut menu.app, x, y);

        assert_eq!(
            menu.item_clicks.get(),
            1,
            "the tap landed inside the item's box and must have run its handler"
        );
        assert_eq!(
            menu.closes.get(),
            1,
            "and closed the menu once, through close_on_item_click — not twice, \
             and not by the backdrop instead"
        );
    }

    /// The other half of the backdrop's job, which the fix must not cost: a tap
    /// that misses the panel still dismisses.
    #[test]
    fn a_tap_outside_the_panel_still_dismisses_and_runs_no_item() {
        let mut menu = mount(None);
        let (ix, iy) = centre(&menu.app, menu.item);

        // Well below the panel, still inside the shell.
        tap(&mut menu.app, ix, iy + 400.0);

        assert_eq!(menu.item_clicks.get(), 0, "nothing was aimed at");
        assert_eq!(menu.closes.get(), 1, "the backdrop caught it");
    }

    /// #317's `absolute` spelling still orders correctly, which is the pin that
    /// **stage B**, not stage C's stylesheet, is what fixed the fault above.
    ///
    /// It is the inverse of the assertion this test was born with. Until stage
    /// B it read `item_clicks == 0` against the *fixed* spelling and documented
    /// that breakage as the reason the backdrop had to be `absolute`; stage B
    /// inverted it; stage C shipped `fixed`, at which point overriding with
    /// `fixed` would only re-test the stylesheet. Written the other way round
    /// it says something the shipped spelling cannot: whichever of the two an
    /// app writes, the `99` and the `100` are compared with each other.
    #[test]
    fn the_absolute_spelling_orders_correctly_too() {
        let mut menu = mount(Some(ABSOLUTE_BACKDROP));
        let (x, y) = centre(&menu.app, menu.item);

        tap(&mut menu.app, x, y);

        assert_eq!(
            menu.item_clicks.get(),
            1,
            "z-index 100 beats 99 in one sequence: the tap reaches the item"
        );
        assert_eq!(
            menu.closes.get(),
            1,
            "and closes the menu once, through close_on_item_click — not by the \
             backdrop instead"
        );
    }

    // ── What stage C buys back ───────────────────────────────────────────
    //
    // #317 narrowed outside-click dismissal from the whole viewport to the
    // popup's clipping ancestor, and stopped a click on the app's own chrome
    // dismissing. Both are behaviours, not tidiness, so both get a fixture that
    // fails against the spelling stage C replaces — `ABSOLUTE_BACKDROP` is that
    // spelling, written back over the shipped stylesheet, so the paired tests
    // below are the measurement rather than a memory of one.
    //
    // Neither sample point may sit where the two spellings agree. A point
    // *inside* the clipping shell is exactly that fixed point: an absolute
    // backdrop covers it and a fixed one covers it, and the existing
    // `a_tap_outside_the_panel_still_dismisses_and_runs_no_item` already pins
    // it. Each fixture asserts its point is outside the shell before it asserts
    // anything about dismissal.

    /// A point outside the 400x300 shell and inside the 800x600 viewport.
    const OUTSIDE_SHELL: (f32, f32) = (600.0, 500.0);

    /// A point on the chrome bar's strip, which the shell starts below.
    const ON_CHROME: (f32, f32) = (400.0, 18.0);

    /// Assert the sample point is somewhere the two spellings can disagree:
    /// outside the shell that clips the panel, but inside the backdrop's own
    /// box either way. What is left to decide the tap is the clip chain and the
    /// paint order — which is the thing under test — and not geometry.
    fn assert_discriminating(menu: &Menu, x: f32, y: f32) {
        let shell = box_of(&menu.app, menu.shell);
        assert!(
            !covers(shell, x, y),
            "({x}, {y}) must be outside the clipping shell {shell:?}, or an \
             absolute backdrop reaches it too and the fixture proves nothing"
        );
        assert!(
            x < VIEWPORT.0 && y < VIEWPORT.1,
            "({x}, {y}) must be inside the viewport"
        );
        let backdrop = box_of(&menu.app, find_backdrop(&menu.app));
        assert!(
            covers(backdrop, x, y),
            "({x}, {y}) must be inside the backdrop's own box {backdrop:?} — \
             both spellings cover it, so what the tap turns on is the clip \
             chain and the paint order, not the box"
        );
    }

    /// **Bought back, half one:** a tap beyond the popup's clipping ancestor
    /// dismisses.
    ///
    /// #317's `absolute` backdrop is positioned inside the popup's own root and
    /// so is clipped by whatever clips the panel — which is CSS, not a rinch
    /// quirk: a scroller in an absolute box's containing-block chain does clip
    /// it. The ±100vw/100vh insets made the *box* cover the viewport, and the
    /// clip then took it back. For a dropdown in a sidebar, a table cell or any
    /// panel smaller than the window, a click in the main content area left the
    /// menu open.
    #[test]
    fn a_tap_outside_the_clipping_shell_dismisses() {
        let mut menu = mount_fixture(Fixture {
            shell: SHELL_SMALL,
            ..Default::default()
        });
        let (x, y) = OUTSIDE_SHELL;
        assert_discriminating(&menu, x, y);

        tap(&mut menu.app, x, y);

        assert_eq!(menu.item_clicks.get(), 0, "nothing was aimed at");
        assert_eq!(
            menu.closes.get(),
            1,
            "a fixed backdrop is not clipped by the shell, so the tap dismisses"
        );
    }

    /// The other side of that measurement: #317's spelling, and the click that
    /// went nowhere.
    #[test]
    fn the_absolute_spelling_did_not_dismiss_from_outside_the_shell() {
        let mut menu = mount_fixture(Fixture {
            shell: SHELL_SMALL,
            backdrop: Some(ABSOLUTE_BACKDROP),
            ..Default::default()
        });
        let (x, y) = OUTSIDE_SHELL;
        assert_discriminating(&menu, x, y);

        tap(&mut menu.app, x, y);

        assert_eq!(
            menu.closes.get(),
            0,
            "the absolute backdrop is clipped to the shell: this tap reached \
             nothing and the menu stayed open. That is the cost stage C undoes"
        );
    }

    /// **Bought back, half two:** a tap on the app's own `position: fixed`
    /// chrome dismisses.
    ///
    /// #324 names this as the second thing #317 gave up.
    ///
    /// **What separates the two spellings here is the clip chain, not the
    /// order** — measured, because the plausible story is the other one. Both
    /// backdrops are entries of the *same* sequence and above the chrome in it:
    /// a hand-rolled titlebar is a fixed box with no `z-index`, so it enters at
    /// `z == 0`, and either backdrop enters at `99`. The `absolute` one carries
    /// one clip — the shell's box, retained because the shell is in its
    /// containing-block chain — and the chrome strip lies above the shell's
    /// origin, so the chain rejects the probe. The `fixed` one carries an empty
    /// chain and covers the viewport.
    ///
    /// So this pair does **not** pin `z-index` arithmetic, and a chrome at a
    /// `z` above `99` would take the tap under either spelling. That is correct
    /// CSS and deliberately not tested here.
    #[test]
    fn a_tap_on_the_apps_own_fixed_chrome_dismisses() {
        let mut menu = mount_fixture(Fixture {
            shell: SHELL_BELOW_CHROME,
            chrome: Some(CHROME_BAR),
            ..Default::default()
        });
        let (x, y) = ON_CHROME;
        assert_discriminating(&menu, x, y);
        let chrome = box_of(&menu.app, menu.chrome.expect("this fixture mounts chrome"));
        assert!(
            covers(chrome, x, y),
            "({x}, {y}) must be on the chrome bar {chrome:?}, or this is just \
             another outside-the-shell sample"
        );

        tap(&mut menu.app, x, y);

        assert_eq!(
            menu.closes.get(),
            1,
            "the backdrop's z-index: 99 is above the chrome's z: auto in one \
             sequence, so the tap dismisses"
        );
        assert_eq!(
            menu.chrome_clicks.get(),
            0,
            "…and the chrome does not also run: one tap, one handler"
        );
    }

    /// The other side again: with #317's spelling the chrome took that tap and
    /// the menu stayed open.
    ///
    /// `chrome_clicks` is what separates "the chrome took the tap" from "the
    /// tap reached nothing at all", which `closes == 0` alone cannot: the tap
    /// did reach a handler, just the wrong one.
    #[test]
    fn the_absolute_spelling_let_the_chrome_take_that_tap() {
        let mut menu = mount_fixture(Fixture {
            shell: SHELL_BELOW_CHROME,
            chrome: Some(CHROME_BAR),
            backdrop: Some(ABSOLUTE_BACKDROP),
        });
        let (x, y) = ON_CHROME;
        assert_discriminating(&menu, x, y);

        tap(&mut menu.app, x, y);

        assert_eq!(menu.chrome_clicks.get(), 1, "the chrome took the tap");
        assert_eq!(
            menu.closes.get(),
            0,
            "…and the menu stayed open. That is the cost stage C undoes"
        );
    }

    // ── The second copy of the same backdrop ─────────────────────────────

    /// Mount a `Select` inside a clipping shell and open it the way a user
    /// does — by tapping its trigger, so the component's own `opened` signal
    /// (which is internal, not a prop) is driven through the real click path.
    ///
    /// Returns the app and the shell's id.
    fn mount_select(shell_style: &'static str) -> (RinchApp, u64) {
        use rinch_components::{Select, SelectOption};

        let shell_id: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
        let shell_id_in = shell_id.clone();

        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let shell = scope.create_element("div");
            shell.set_attribute("style", shell_style);
            shell_id_in.set(Some(shell.node_id().0));

            let select = Select {
                placeholder: "Pick one".into(),
                data: vec![
                    SelectOption::new("a", "Alpha"),
                    SelectOption::new("b", "Beta"),
                ],
                ..Default::default()
            }
            .render(scope, &[]);
            shell.append_child(&select);
            shell
        });

        app.mount_component(VIEWPORT.0, VIEWPORT.1);
        {
            let doc = app.doc.as_ref().unwrap();
            let mut d = doc.borrow_mut();
            d.load_css(&rinch_components::generate_component_css());
            d.recompute_all_styles_full();
        }
        app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);

        let shell = shell_id.get().expect("the shell's node id");
        (app, shell)
    }

    /// `aria-expanded` on the trigger, which the component keeps in step with
    /// its `opened` signal — the observable the option list's visibility and
    /// the backdrop's both derive from.
    fn select_is_open(app: &RinchApp) -> bool {
        let trigger = find_by_class(app, "rinch-select__input");
        let doc = app.doc.as_ref().unwrap();
        let d = doc.borrow();
        d.tree
            .get(trigger)
            .and_then(|n| n.attributes().get("aria-expanded"))
            .map(|v| v == "true")
            .expect("the trigger carries aria-expanded")
    }

    /// `Select` renders a **second copy** of the same backdrop — its own
    /// stylesheet rule, at `z-index: 299` under the option list's `300` — and
    /// carried no hit-test coverage at all until stage C, so a regression in it
    /// was silent. Same measurement as the dropdown's: opened, then tapped
    /// beyond the shell that clips it.
    #[test]
    fn a_select_dismisses_from_outside_its_clipping_shell() {
        let (mut app, shell) = mount_select(SHELL_SMALL);

        let trigger = find_by_class(&app, "rinch-select__input");
        let (tx, ty) = centre(&app, trigger);
        tap(&mut app, tx, ty);
        app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);
        assert!(select_is_open(&app), "the tap on the trigger opened it");

        let (x, y) = OUTSIDE_SHELL;
        assert!(
            !covers(box_of(&app, shell), x, y),
            "({x}, {y}) must be outside the shell that clips the option list, \
             or the two spellings agree there and this proves nothing"
        );
        assert!(
            covers(
                box_of(&app, find_by_class(&app, "rinch-select__backdrop")),
                x,
                y
            ),
            "…and inside the backdrop's own box, so what decides the tap is the \
             clip chain and not the geometry"
        );

        tap(&mut app, x, y);
        app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);

        assert!(
            !select_is_open(&app),
            "a tap beyond the option list's clipping ancestor must close it"
        );
    }
}

#[cfg(test)]
mod pointer_cancel_tests {
    use super::*;
    use std::cell::Cell;

    /// A `draggable` div carrying a live click handler, which is the shape that
    /// makes the trap visible: `MouseDown` on a draggable arms a *pending* drag
    /// rather than clicking, and it is `MouseUp` that later decides between
    /// "the threshold was never crossed, so this was a click" and "this was a
    /// drag". A cancel has to reach in between those two.
    fn mount_draggable() -> (RinchApp, (f32, f32), Rc<Cell<usize>>) {
        let clicks: Rc<Cell<usize>> = Rc::new(Cell::new(0));
        let clicks_in = clicks.clone();
        let id: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
        let id_in = id.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            let row = scope.create_element("div");
            row.set_attribute("style", "width: 200px; height: 40px");
            row.set_attribute("draggable", "true");
            let rid = scope.register_handler({
                let clicks = clicks_in.clone();
                move || clicks.set(clicks.get() + 1)
            });
            row.set_attribute("data-rid", &rid.0.to_string());
            root.append_child(&row);
            id_in.set(Some(row.node_id().0));
            root
        });
        app.mount_component(800.0, 600.0);
        app.resolve_and_repaint(800.0, 600.0);
        let row_id = id.get().expect("node id captured at mount");
        let centre = {
            let d = app.doc.as_ref().unwrap().borrow();
            let (ax, ay, ax_w, ay_h) = painted_element_box(&d.tree, row_id);
            (ax + ax_w / 2.0, ay + ay_h / 2.0)
        };
        (app, centre, clicks)
    }

    fn send(app: &mut RinchApp, event: PlatformEvent) -> Vec<AppAction> {
        app.handle_event(event, (800, 600), 1.0)
    }

    fn press(x: f32, y: f32) -> PlatformEvent {
        PlatformEvent::MouseDown {
            x,
            y,
            button: MouseButton::Left,
        }
    }

    fn release(x: f32, y: f32) -> PlatformEvent {
        PlatformEvent::MouseUp {
            x,
            y,
            button: MouseButton::Left,
        }
    }

    /// The whole point of the event, stated as the difference between two
    /// otherwise identical gestures. Press and release is a click; press,
    /// cancel, release is nothing at all.
    ///
    /// This is the trap stage 3 walks into without it: once a moving finger
    /// emits a real `MouseDown`/`MouseUp` pair, every flick through a list ends
    /// in a click on whichever row it started on, because `MouseUp` is where
    /// `handle_click` fires. The cancel is what takes the press off the table
    /// while the finger is still moving.
    #[test]
    fn a_cancel_between_press_and_release_leaves_no_click_behind() {
        let (mut app, (x, y), clicks) = mount_draggable();

        // Control: the same two events, uninterrupted, are a click.
        send(&mut app, press(x, y));
        send(&mut app, release(x, y));
        assert_eq!(clicks.get(), 1, "precondition: press+release clicks");

        send(&mut app, press(x, y));
        assert!(
            app.pending_drag.is_some(),
            "precondition: a press on a draggable arms a pending drag"
        );

        send(&mut app, PlatformEvent::PointerCancel);
        assert!(
            app.pending_drag.is_none(),
            "the cancel drops the pending drag rather than deferring it"
        );
        assert!(
            app.doc
                .as_ref()
                .unwrap()
                .borrow()
                .tree
                .interaction
                .active_node
                .is_none(),
            ":active must not stick to an element that is no longer pressed"
        );

        send(&mut app, release(x, y));
        assert_eq!(
            clicks.get(),
            1,
            "the release after a cancel completes nothing"
        );
    }

    /// The gesture after a cancelled one is an ordinary gesture. A cancel is a
    /// teardown, not a mode.
    #[test]
    fn a_press_after_a_cancelled_one_clicks_normally() {
        let (mut app, (x, y), clicks) = mount_draggable();

        send(&mut app, press(x, y));
        send(&mut app, PlatformEvent::PointerCancel);
        send(&mut app, release(x, y));
        assert_eq!(clicks.get(), 0);

        send(&mut app, press(x, y));
        send(&mut app, release(x, y));
        assert_eq!(clicks.get(), 1, "the next press is just a press");
    }

    /// Most gestures start over something that is not draggable and holds
    /// nothing, and on Android every scroll now sends one of these. A cancel
    /// with nothing in flight must therefore be free — no repaint asked for, no
    /// state disturbed.
    #[test]
    fn a_cancel_with_nothing_in_flight_asks_for_no_repaint() {
        let (mut app, (x, y), clicks) = mount_draggable();

        let actions = send(&mut app, PlatformEvent::PointerCancel);
        assert!(
            actions.is_empty(),
            "nothing was released, so nothing needs redrawing, got {actions:?}"
        );

        send(&mut app, press(x, y));
        send(&mut app, release(x, y));
        assert_eq!(clicks.get(), 1, "and the document is untouched");
    }
}

#[cfg(test)]
mod wheel_scroll_dispatch_tests {
    use super::*;
    use rinch_core::events::{ScrollCallback, ScrollEvent, register_scroll_handler};

    /// A mounted scroll container and everything a test needs to poke it: its
    /// node id, a point inside it, and every `scrollTop` its `onscroll` handler
    /// has been handed.
    struct Scroller {
        app: RinchApp,
        id: u64,
        centre: (f32, f32),
        fired: Rc<RefCell<Vec<ScrollEvent>>>,
    }

    /// A scroll container with `data-onscroll` wired to a recorder, sized by the
    /// caller so one fixture covers "scrolls sideways", "scrolls down" and
    /// "scrolls both ways".
    fn mount_scroller(container_style: &str, content_style: &str) -> Scroller {
        let fired: Rc<RefCell<Vec<ScrollEvent>>> = Rc::new(RefCell::new(Vec::new()));
        let fired_in = fired.clone();
        let handler_id = register_scroll_handler(ScrollCallback::from(move |ev: ScrollEvent| {
            fired_in.borrow_mut().push(ev);
        }));
        let container_style = container_style.to_string();
        let content_style = content_style.to_string();
        let id: Rc<RefCell<Option<u64>>> = Rc::new(RefCell::new(None));
        let id_in = id.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let container = scope.create_element("div");
            container.set_attribute("style", &container_style);
            container.set_attribute("data-onscroll", &handler_id.0.to_string());
            let content = scope.create_element("div");
            content.set_attribute("style", &content_style);
            container.append_child(&content);
            *id_in.borrow_mut() = Some(container.node_id().0);
            container
        });
        app.mount_component(800.0, 600.0);
        app.resolve_and_repaint(800.0, 600.0);
        let container_id = id.borrow().expect("node id captured at mount");
        let centre = {
            let d = app.doc.as_ref().unwrap().borrow();
            let (ax, ay, ax_w, ay_h) = painted_element_box(&d.tree, container_id);
            (ax + ax_w / 2.0, ay + ay_h / 2.0)
        };
        Scroller {
            app,
            id: container_id,
            centre,
            fired,
        }
    }

    /// Wheel deltas are the *content's* movement, so a negative delta_x scrolls
    /// right — the same sign convention the touch recogniser emits with.
    ///
    /// `pub(super)` so `overlay_scroll_lock_tests` drives its wheel through the
    /// same two lines rather than a second copy that could drift in its sign
    /// convention or its viewport.
    pub(super) fn wheel(app: &mut RinchApp, (x, y): (f32, f32), delta_x: f64, delta_y: f64) {
        app.handle_event(
            PlatformEvent::MouseWheel {
                x,
                y,
                delta_x,
                delta_y,
            },
            (800, 600),
            1.0,
        );
    }

    /// `(scroll_left, scroll_top)` of one container. See [`wheel`] for why this
    /// is `pub(super)`.
    pub(super) fn offsets(app: &RinchApp, id: u64) -> (f64, f64) {
        let d = app.doc.as_ref().unwrap().borrow();
        d.tree.get(id).unwrap().scroll_offset
    }

    /// The gap this fixes: a container scrolled sideways moved its content and
    /// told nobody, while the identical vertical gesture fired `onscroll`. On a
    /// phone that is half of every scroll going unreported.
    #[test]
    fn a_horizontal_scroll_dispatches_its_onscroll_handler() {
        let Scroller {
            mut app,
            id,
            centre,
            fired,
        } = mount_scroller(
            "width: 100px; height: 50px; overflow-x: auto",
            "width: 500px; height: 20px",
        );

        wheel(&mut app, centre, -30.0, 0.0);

        assert_eq!(offsets(&app, id).0, 30.0, "precondition: the strip moved");
        assert_eq!(
            fired.borrow().len(),
            1,
            "the handler fires for the axis that moved"
        );
        // #177: the payload carries the axis that actually moved. Before
        // `ScrollEvent` this was a bare `scroll_top` and a horizontal-only
        // scroller fired an event that said nothing — the listener learned that
        // *something* happened and had to go back to the DOM to find out what.
        assert_eq!(
            fired.borrow()[0],
            ScrollEvent::new(0.0, 30.0),
            "scroll_left is the news; scroll_top is unchanged because this \
             container only scrolls sideways"
        );
    }

    /// A scroll that moves nothing — already hard against the edge — is not a
    /// scroll, and must not fire. The vertical half has always worked this way.
    #[test]
    fn a_horizontal_scroll_that_moves_nothing_does_not_dispatch() {
        let Scroller {
            mut app,
            id,
            centre,
            fired,
        } = mount_scroller(
            "width: 100px; height: 50px; overflow-x: auto",
            "width: 500px; height: 20px",
        );

        wheel(&mut app, centre, 30.0, 0.0);

        assert_eq!(offsets(&app, id).0, 0.0, "already at the left edge");
        assert!(fired.borrow().is_empty());
    }

    /// The behaviour that already worked, asserted so the rewrite of the
    /// dispatch bookkeeping cannot quietly drop it.
    #[test]
    fn a_vertical_scroll_still_dispatches_with_its_new_top() {
        let Scroller {
            mut app,
            id,
            centre,
            fired,
        } = mount_scroller(
            "width: 100px; height: 50px; overflow-y: auto",
            "width: 20px; height: 500px",
        );

        wheel(&mut app, centre, 0.0, -40.0);

        assert_eq!(offsets(&app, id).1, 40.0);
        // The number `virtual_list` keys off, in the field it now reads.
        assert_eq!(*fired.borrow(), vec![ScrollEvent::new(40.0, 0.0)]);
        assert_eq!(fired.borrow()[0].scroll_top, 40.0);
    }

    /// A diagonal flick moves one container on both axes. `onscroll` means "this
    /// element scrolled", not "this element scrolled vertically", so it fires
    /// once — twice would make a handler that counts, or that starts an
    /// animation, do it double on the diagonal frames of every flick.
    #[test]
    fn a_diagonal_scroll_of_one_container_dispatches_once() {
        let Scroller {
            mut app,
            id,
            centre,
            fired,
        } = mount_scroller(
            "width: 100px; height: 50px; overflow: auto",
            "width: 500px; height: 500px",
        );

        wheel(&mut app, centre, -30.0, -40.0);

        assert_eq!(
            offsets(&app, id),
            (30.0, 40.0),
            "precondition: both axes moved"
        );
        assert_eq!(
            *fired.borrow(),
            vec![ScrollEvent::new(40.0, 30.0)],
            "one event, carrying BOTH new offsets — the payload is read back \
             after both axes have been applied, so neither is stale"
        );
    }

    /// A diagonal wheel over a sideways strip inside a vertically scrolling
    /// page goes to one container, the nearest that can move toward it: the
    /// strip, which takes the sideways part and drops the rest — measured in
    /// Chrome and Firefox (Playwright builds), a `(30, 40)` wheel over such a
    /// strip moves it `(30, 0)` and the page not at all. Until the review of
    /// #2084 the two axes went to two containers here, each with its event.
    #[test]
    fn a_diagonal_scroll_over_two_containers_goes_to_the_nearer_one() {
        let outer_fired: Rc<RefCell<Vec<ScrollEvent>>> = Rc::new(RefCell::new(Vec::new()));
        let inner_fired: Rc<RefCell<Vec<ScrollEvent>>> = Rc::new(RefCell::new(Vec::new()));
        let outer_in = outer_fired.clone();
        let inner_in = inner_fired.clone();
        let outer_handler =
            register_scroll_handler(ScrollCallback::from(move |ev: ScrollEvent| {
                outer_in.borrow_mut().push(ev);
            }));
        let inner_handler =
            register_scroll_handler(ScrollCallback::from(move |ev: ScrollEvent| {
                inner_in.borrow_mut().push(ev);
            }));
        let ids: Rc<RefCell<Option<(u64, u64)>>> = Rc::new(RefCell::new(None));
        let ids_in = ids.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let page = scope.create_element("div");
            page.set_attribute("style", "width: 300px; height: 100px; overflow-y: auto");
            page.set_attribute("data-onscroll", &outer_handler.0.to_string());
            let strip = scope.create_element("div");
            strip.set_attribute("style", "width: 100px; height: 400px; overflow-x: auto");
            strip.set_attribute("data-onscroll", &inner_handler.0.to_string());
            let wide = scope.create_element("div");
            wide.set_attribute("style", "width: 500px; height: 400px");
            strip.append_child(&wide);
            page.append_child(&strip);
            *ids_in.borrow_mut() = Some((page.node_id().0, strip.node_id().0));
            page
        });
        app.mount_component(800.0, 600.0);
        app.resolve_and_repaint(800.0, 600.0);
        let (page_id, strip_id) = ids.borrow().expect("node ids captured at mount");
        // A point inside both boxes. Not the strip's centre: the strip is 400
        // tall inside a 100-tall page, so its middle is clipped away and the
        // wheel would land on the page instead.
        let point = {
            let d = app.doc.as_ref().unwrap().borrow();
            let (ax, ay, _, _) = painted_element_box(&d.tree, strip_id);
            (ax + 50.0, ay + 25.0)
        };

        wheel(&mut app, point, -30.0, -40.0);

        assert_eq!(offsets(&app, strip_id).0, 30.0, "the strip took the wheel");
        assert_eq!(offsets(&app, page_id).1, 0.0, "the page did not move");
        assert_eq!(*outer_fired.borrow(), vec![], "the page did not scroll");
        assert_eq!(
            *inner_fired.borrow(),
            vec![ScrollEvent::new(0.0, 30.0)],
            "the strip scrolled sideways, and reports its own offsets"
        );

        // A vertical wheel, which the strip cannot follow, scrolls the page.
        wheel(&mut app, point, 0.0, -40.0);
        assert_eq!(offsets(&app, page_id).1, 40.0);
        assert_eq!(*outer_fired.borrow(), vec![ScrollEvent::new(40.0, 0.0)]);
    }

    /// `virtual_list` is the in-tree consumer that *keys off* the payload: it
    /// mounts the row range covering `scroll_top`. The `ScrollEvent` change
    /// moved that number out of the callback's only argument and into a field,
    /// so this drives the whole wire — wheel, dispatch, `ev.scroll_top`, window
    /// recompute — rather than asserting on the payload alone.
    #[test]
    fn virtual_list_still_windows_off_the_vertical_offset() {
        let list_id: Rc<RefCell<Option<u64>>> = Rc::new(RefCell::new(None));
        let list_in = list_id.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let outer = scope.create_element("div");
            outer.set_attribute("style", "width: 200px; height: 100px");
            let list = rinch_core::virtual_list(
                scope,
                20.0,
                || (0..1000).collect::<Vec<i32>>(),
                |i: &i32| *i,
                0,
                |i: i32, scope: &mut RenderScope| {
                    let row = scope.create_element("div");
                    row.set_attribute("style", "height: 20px");
                    row.set_attribute("data-row", &i.to_string());
                    row
                },
            );
            *list_in.borrow_mut() = Some(list.node_id().0);
            outer.append_child(&list);
            outer
        });
        app.mount_component(800.0, 600.0);
        app.resolve_and_repaint(800.0, 600.0);
        let list = list_id.borrow().expect("list captured at mount");
        // The window div is the container's second child (spacer first).
        let win = {
            let d = app.doc.as_ref().unwrap().borrow();
            let kids = &d.tree.get(list).unwrap().children;
            assert_eq!(
                &d.tree.get(kids[1]).unwrap().attributes()["class"],
                "rinch-vlist__window"
            );
            kids[1]
        };

        let first_row = |app: &RinchApp| -> i32 {
            let d = app.doc.as_ref().unwrap().borrow();
            let kids = &d.tree.get(win).unwrap().children;
            assert!(!kids.is_empty(), "the window renders rows");
            d.tree.get(kids[0]).unwrap().attributes()["data-row"]
                .parse()
                .unwrap()
        };
        assert_eq!(first_row(&app), 0, "precondition: windowed at the top");

        let centre = {
            let d = app.doc.as_ref().unwrap().borrow();
            let (ax, ay, ax_w, ay_h) = painted_element_box(&d.tree, list);
            (ax + ax_w / 2.0, ay + ay_h / 2.0)
        };
        wheel(&mut app, centre, 0.0, -400.0);

        assert_eq!(offsets(&app, list).1, 400.0, "the list scrolled down");
        assert_eq!(
            first_row(&app),
            20,
            "the window re-mounted from row 400/20 — `scroll_top` reached the \
             list unchanged"
        );
    }
}

/// The desktop horizontal scrollbar (#178): hit-tested, dragged, and — with
/// both bars up — the corner that belongs to neither.
#[cfg(test)]
mod horizontal_scrollbar_tests {
    use super::hit_testing::{SCROLLBAR_HIT_THICKNESS, find_scrollbar_hit};
    use super::*;
    use rinch_core::events::{ScrollCallback, ScrollEvent, register_scroll_handler};

    struct Bars {
        app: RinchApp,
        id: u64,
        /// Absolute origin and size of the scroll container.
        rect: (f32, f32, f32, f32),
        fired: Rc<RefCell<Vec<ScrollEvent>>>,
    }

    /// A scroll container with `data-onscroll` wired to a recorder and a single
    /// child sized by the caller, so one fixture covers "overflows sideways",
    /// "overflows down" and "overflows both ways".
    fn mount(container_style: &str, content_style: &str) -> Bars {
        let fired: Rc<RefCell<Vec<ScrollEvent>>> = Rc::new(RefCell::new(Vec::new()));
        let fired_in = fired.clone();
        let handler_id = register_scroll_handler(ScrollCallback::from(move |ev: ScrollEvent| {
            fired_in.borrow_mut().push(ev);
        }));
        let container_style = container_style.to_string();
        let content_style = content_style.to_string();
        let id: Rc<RefCell<Option<u64>>> = Rc::new(RefCell::new(None));
        let id_in = id.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let container = scope.create_element("div");
            container.set_attribute("style", &container_style);
            container.set_attribute("data-onscroll", &handler_id.0.to_string());
            let content = scope.create_element("div");
            content.set_attribute("style", &content_style);
            container.append_child(&content);
            *id_in.borrow_mut() = Some(container.node_id().0);
            container
        });
        app.mount_component(800.0, 600.0);
        app.resolve_and_repaint(800.0, 600.0);
        let container_id = id.borrow().expect("node id captured at mount");
        let rect = {
            let d = app.doc.as_ref().unwrap().borrow();
            let (ax, ay, ax_w, ay_h) = painted_element_box(&d.tree, container_id);
            (ax, ay, ax_w, ay_h)
        };
        Bars {
            app,
            id: container_id,
            rect,
            fired,
        }
    }

    fn press(app: &mut RinchApp, (x, y): (f32, f32)) {
        app.handle_event(
            PlatformEvent::MouseDown {
                x,
                y,
                button: rinch_platform::MouseButton::Left,
            },
            (800, 600),
            1.0,
        );
    }

    fn drag_to(app: &mut RinchApp, (x, y): (f32, f32)) {
        app.handle_event(PlatformEvent::MouseMove { x, y }, (800, 600), 1.0);
    }

    fn offsets(app: &RinchApp, id: u64) -> (f64, f64) {
        let d = app.doc.as_ref().unwrap().borrow();
        d.tree.get(id).unwrap().scroll_offset
    }

    const WIDE: &str = "width: 200px; height: 100px; overflow-x: auto";
    const TALL: &str = "width: 200px; height: 100px; overflow-y: auto";
    const BOTH: &str = "width: 200px; height: 100px; overflow: auto";

    /// The gap: a container that overflows sideways had no bar to hit, so a
    /// user with an ordinary mouse could not pan it at all.
    #[test]
    fn the_bottom_edge_of_a_horizontal_scroller_hits_its_scrollbar() {
        let Bars { app, id, rect, .. } = mount(WIDE, "width: 800px; height: 40px");
        let (x, y, w, h) = rect;
        let d = app.doc.as_ref().unwrap().borrow();

        let hit = find_scrollbar_hit(&d.tree, x + w / 2.0, y + h - 2.0)
            .expect("the bottom strip is the horizontal scrollbar");
        assert_eq!(hit.node_id, id);
        assert_eq!(hit.axis, ScrollAxis::Horizontal);
        assert_eq!(hit.track.content, 800.0, "content extent along the axis");
        assert_eq!(hit.track.visible, 200.0, "visible extent along the axis");

        // And nothing on the right-hand edge: this container does not scroll
        // vertically, so there is no vertical bar to grab.
        assert!(
            find_scrollbar_hit(&d.tree, x + w - 2.0, y + h / 2.0).is_none(),
            "no vertical bar on a horizontal-only scroller"
        );
    }

    /// The behaviour that already worked, pinned so the axis generalisation
    /// cannot quietly drop it.
    #[test]
    fn the_right_edge_of_a_vertical_scroller_still_hits_its_scrollbar() {
        let Bars { app, id, rect, .. } = mount(TALL, "width: 40px; height: 800px");
        let (x, y, w, h) = rect;
        let d = app.doc.as_ref().unwrap().borrow();

        let hit = find_scrollbar_hit(&d.tree, x + w - 2.0, y + h / 2.0)
            .expect("the right strip is the vertical scrollbar");
        assert_eq!(hit.node_id, id);
        assert_eq!(hit.axis, ScrollAxis::Vertical);
        assert_eq!(hit.track.content, 800.0);
        assert_eq!(hit.track.visible, 100.0);
        assert!(
            find_scrollbar_hit(&d.tree, x + w / 2.0, y + h - 2.0).is_none(),
            "no horizontal bar on a vertical-only scroller"
        );
    }

    /// The corner. With both bars up their strips would overlap in a square at
    /// the bottom-right and one would silently win every click there. Neither
    /// claims it — which also matches the paint pass, where both tracks give up
    /// the same square so no thumb that fits its track is drawn in it (#444,
    /// `scrollbar_corner_444_tests`; a thumb never outgrows its track, #1141).
    #[test]
    fn the_corner_between_two_scrollbars_belongs_to_neither() {
        let Bars { app, rect, .. } = mount(BOTH, "width: 800px; height: 800px");
        let (x, y, w, h) = rect;
        let d = app.doc.as_ref().unwrap().borrow();
        let t = SCROLLBAR_HIT_THICKNESS;

        assert!(
            find_scrollbar_hit(&d.tree, x + w - 2.0, y + h - 2.0).is_none(),
            "the corner square hits no scrollbar"
        );

        // Both bars still exist — they have merely given up the corner. Just
        // clear of it, each strip answers for its own axis.
        let above_corner = find_scrollbar_hit(&d.tree, x + w - 2.0, y + h - t - 2.0)
            .expect("the vertical bar runs up to the corner");
        assert_eq!(above_corner.axis, ScrollAxis::Vertical);
        let left_of_corner = find_scrollbar_hit(&d.tree, x + w - t - 2.0, y + h - 2.0)
            .expect("the horizontal bar runs left of the corner");
        assert_eq!(left_of_corner.axis, ScrollAxis::Horizontal);
    }

    /// Press then drag the horizontal thumb: `scroll_offset.0` follows the
    /// pointer's *x*, and `.1` is untouched.
    #[test]
    fn dragging_the_horizontal_thumb_scrolls_sideways() {
        let Bars {
            mut app,
            id,
            rect,
            fired,
        } = mount(WIDE, "width: 800px; height: 40px");
        let (x, y, w, h) = rect;

        // Press at the left end of the track: jump-to-click lands at 0.
        press(&mut app, (x + 2.0, y + h - 2.0));
        assert_eq!(offsets(&app, id), (0.0, 0.0));

        // Drag half the thumb's travel. The thumb here is 196 * 200/800 = 49
        // long on a 196px track, so it can travel 147 over 600px of scroll —
        // and the scroll a drag produces is `moved * max_scroll / thumb_travel`
        // (#400). No border, no padding, and the thumb is clear of the 20px
        // minimum, which is the one case where the old
        // `moved / track * content` happened to agree: both give 400.
        let moved = (w - 4.0) / 2.0;
        drag_to(&mut app, (x + 2.0 + moved, y + h - 2.0));

        let (left, top) = offsets(&app, id);
        assert!(left > 0.0, "the container scrolled right, got {left}");
        assert_eq!(top, 0.0, "the vertical offset is untouched");
        let thumb_travel = 196.0 - 196.0 * 200.0 / 800.0;
        assert_eq!(
            left,
            moved as f64 * (800.0 - 200.0) / thumb_travel,
            "the thumb follows the pointer"
        );

        // And the app was told, on the axis that moved (#177).
        let last = *fired.borrow().last().expect("onscroll fired");
        assert_eq!(last, ScrollEvent::new(0.0, left));
    }

    /// The vertical drag, unchanged by the generalisation.
    #[test]
    fn dragging_the_vertical_thumb_still_scrolls_down() {
        let Bars {
            mut app,
            id,
            rect,
            fired,
        } = mount(TALL, "width: 40px; height: 800px");
        let (x, y, w, h) = rect;

        press(&mut app, (x + w - 2.0, y + 2.0));
        assert_eq!(offsets(&app, id), (0.0, 0.0));

        let moved = (h - 4.0) / 2.0;
        drag_to(&mut app, (x + w - 2.0, y + 2.0 + moved));

        let (left, top) = offsets(&app, id);
        assert_eq!(left, 0.0, "the horizontal offset is untouched");
        // 100px of an 800px document is a 12px thumb, which paint draws at the
        // 20px minimum — so it travels 76 of the 96px track, not 84. This used
        // to read `(moved / 96) * 800` = 400, which moved the thumb 43.4px for
        // a 48px drag; the thumb lagged the pointer (#400).
        let thumb_travel = 96.0 - 20.0;
        // Floored to the device pixel grid (scale 1 here), #1543.
        assert_eq!(top, (moved as f64 * (800.0 - 100.0) / thumb_travel).floor());
        assert_eq!(
            *fired.borrow().last().expect("onscroll fired"),
            ScrollEvent::new(top, 0.0)
        );
    }

    /// Jump-to-click at the far end of the track scrolls all the way. Pins
    /// `ScrollbarTrack::scroll_for_click` against the same track paint draws
    /// on: the press used to measure the track across the container's content
    /// box, so on a padded or bordered container the end of the track was not
    /// where the end of the thumb's travel was (#400).
    #[test]
    fn pressing_the_far_end_of_the_track_scrolls_to_the_end() {
        let Bars {
            mut app, id, rect, ..
        } = mount(TALL, "width: 40px; height: 800px");
        let (x, y, w, h) = rect;

        // The track runs from `margin` to `height - margin` in the container's
        // own space, so its far end is `h - 2`.
        press(&mut app, (x + w - 2.0, y + h - 2.0));
        assert_eq!(
            offsets(&app, id),
            (0.0, 800.0 - 100.0),
            "the end of the track is the end of the content"
        );
    }

    /// Jump-to-click in the *middle* of the track pins the mapping's slope,
    /// not just its endpoints. The far-end pin above and the press-at-start
    /// assertions in the drag tests both saturate the clamp, so a
    /// `scroll_for_click` whose denominator is wrong — `thumb_travel` instead
    /// of `track_len`, say — still lands them on 0 and `max_scroll` and
    /// survives; review mutation-testing found exactly that mutant alive.
    /// Halfway down a 96px track is halfway through 700px of scroll, and only
    /// the correct denominator says so ((50-2)/76 * 700 ≈ 442 for the mutant).
    #[test]
    fn pressing_the_middle_of_the_track_scrolls_proportionally() {
        let Bars {
            mut app, id, rect, ..
        } = mount(TALL, "width: 40px; height: 800px");
        let (x, y, w, _h) = rect;

        // pos = 50 on a track running [2, 98): ratio (50-2)/96 = 0.5 exactly.
        press(&mut app, (x + w - 2.0, y + 50.0));
        assert_eq!(
            offsets(&app, id),
            (0.0, (50.0 - 2.0) / 96.0 * 700.0),
            "halfway along the track is halfway through the scroll range"
        );
    }

    /// A thumb that moves must dirty where it *was* as well as where it now is,
    /// or the software renderer's dirty-region caching leaves the old thumb
    /// painted — #173's failure mode. It does, because the thumb lives inside
    /// the container's own layout rect and every scroll marks that whole rect
    /// paint-dirty; this pins the property rather than the mechanism.
    #[test]
    fn a_moving_horizontal_thumb_dirties_its_old_rect_as_well_as_its_new_one() {
        let Bars {
            mut app, id, rect, ..
        } = mount(WIDE, "width: 800px; height: 40px");
        let (x, y, w, h) = rect;

        press(&mut app, (x + 2.0, y + h - 2.0));
        // Clear the frame's dirty bookkeeping, then move the thumb.
        app.resolve_and_repaint(800.0, 600.0);
        {
            let mut d = app.doc.as_ref().unwrap().borrow_mut();
            d.tree.damage.paint_dirty_nodes.clear();
        }
        drag_to(&mut app, (x + 2.0 + (w - 4.0) / 2.0, y + h - 2.0));

        let d = app.doc.as_ref().unwrap().borrow();
        assert!(
            d.tree.damage.paint_dirty_nodes.contains(&id),
            "the scroll container is paint-dirty after the thumb moved"
        );
        let region = rinch_dom::paint::compute_dirty_region(&d.tree, 1.0, 800.0, 600.0)
            .expect("a dirty region");
        // The thumb travels along the bottom edge inside the container's box,
        // so the whole strip — old position at the left end, new position mid
        // track — is inside the region.
        assert!(
            region.x0 <= x as f64 && region.x1 >= (x + w) as f64,
            "the region spans the whole track, not just the new thumb: {region:?}"
        );
        assert!(
            region.y0 <= (y + h - 8.0) as f64 && region.y1 >= (y + h) as f64,
            "and covers the bottom edge the thumb sits on: {region:?}"
        );
    }
}

/// Caret placement from a click inside a multi-line text field.
///
/// A `<textarea>` between two blocks is laid out by an inline formatting
/// context, and the anonymous block box the IFC wraps it in clones the
/// *containing block's* computed style, padding included. Paint and hit testing
/// both add that content-box offset; the caret
/// arithmetic summed the parent chain and did not, so it measured the click
/// against a box one padding higher than the one on screen and put the caret a
/// line below the finger. Invisible in an `<input>` — there is only one line to
/// land on — which is why it survived every single-line text-input test.
#[cfg(test)]
mod input_caret_hit_tests {
    use super::*;
    use rinch_core::events::{InputCallback, register_input_handler};
    use std::cell::Cell;
    use std::ops::Range;

    const VIEWPORT: (f32, f32) = (393.0, 852.0);

    /// Six numbered lines. Distinct, and each one its own line in the layout.
    const VALUE: &str = "line zero\nline one\nline two\nline three\nline four\nline five";

    /// The app screen this was found on: a padded scrolling column with a note,
    /// the field, and room under it. The padding is what the field's painted
    /// origin picks up and a plain parent-chain sum does not.
    fn mount_field() -> (RinchApp, u64) {
        let oninput_id = register_input_handler(InputCallback::new(|_| {}));
        let id: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
        let id_in = id.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            let column = scope.create_element("div");
            column.set_attribute("style", "padding: 14px 22px 0; overflow-y: auto;");
            let note = scope.create_element("div");
            note.set_attribute("style", "font-size: 12px;");
            note.append_child(&scope.create_text("Chords over the words."));
            let field = scope.create_element("textarea");
            field.set_attribute(
                "style",
                "width: 100%; padding: 14px 15px; border: 1px solid #ccc; \
                 font-family: monospace; font-size: 13.5px; line-height: 1.5;",
            );
            field.set_attribute("rows", "12");
            field.set_attribute("value", VALUE);
            field.set_attribute("data-oninput", &oninput_id.0.to_string());
            let room = scope.create_element("div");
            room.set_attribute("style", "height: 320px;");
            column.append_child(&note);
            column.append_child(&field);
            column.append_child(&room);
            root.append_child(&column);
            id_in.set(Some(field.node_id().0));
            root
        });
        app.mount_component(VIEWPORT.0, VIEWPORT.1);
        app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);
        (
            app,
            id.get().expect("the field's node id, captured at mount"),
        )
    }

    fn click(app: &mut RinchApp, x: f32, y: f32) {
        let window = (VIEWPORT.0 as u32, VIEWPORT.1 as u32);
        app.handle_event(
            PlatformEvent::MouseDown {
                x,
                y,
                button: MouseButton::Left,
            },
            window,
            1.0,
        );
        app.handle_event(
            PlatformEvent::MouseUp {
                x,
                y,
                button: MouseButton::Left,
            },
            window,
            1.0,
        );
    }

    /// Where the painter puts the field's text: the origin of its first line box
    /// and, per visual line, `(top, height, byte range)` relative to that origin.
    ///
    /// Built with the builder and origin `paint_input_value` uses, against the
    /// *document's* font context, so this is the geometry actually on screen on whatever machine
    /// runs the test rather than a second guess at it.
    #[allow(clippy::type_complexity)]
    fn painted_lines(app: &mut RinchApp, id: u64) -> ((f32, f32), Vec<(f32, f32, Range<usize>)>) {
        let doc = app.doc.clone().expect("mounted");
        let mut d = doc.borrow_mut();
        // The painted box already carries the IFC content-box offset, which
        // this used to add on top of a plain parent-chain sum (#203).
        let (box_x, box_y, _, _) = painted_element_box(&d.tree, id);

        let mut layout_cx: parley::LayoutContext<peniko::Brush> = parley::LayoutContext::new();
        let d = &mut *d;
        let scroll =
            rinch_dom::form_control::field_scroll(&d.tree, &mut d.font_cx, &mut layout_cx, id);
        let node = d.tree.get(id).expect("the field");
        // Paint's own builder and origin (#827), not a copy of them: a copy
        // is what drifted from paint before (#320).
        let layout = rinch_dom::form_control::field_text_layout(
            node,
            VALUE,
            1.0,
            None,
            &mut d.font_cx,
            &mut layout_cx,
        );
        let (ox, oy) = rinch_dom::form_control::field_text_origin(node, &layout, 1.0, scroll);

        let lines = layout
            .lines()
            .map(|line| {
                let m = line.metrics();
                (m.content_block_min_coord, m.line_height, line.text_range())
            })
            .collect();
        ((box_x + ox, box_y + oy), lines)
    }

    /// The fault: a click on the middle of a painted line must put the caret on
    /// *that* line. Before the fix every one of them landed a line low.
    #[test]
    fn a_click_lands_on_the_line_it_was_aimed_at() {
        let (mut app, field) = mount_field();
        let ((text_x, text_y), lines) = painted_lines(&mut app, field);
        assert_eq!(lines.len(), 6, "one visual line per source line");

        for (n, (top, height, range)) in lines.iter().enumerate() {
            click(&mut app, text_x + 2.0, text_y + top + height / 2.0);
            let caret = app
                .focused_input_state
                .as_ref()
                .expect("the click focused the field")
                .selection
                .head
                .0;
            assert!(
                range.contains(&caret) || (n + 1 == lines.len() && caret == range.end),
                "a click on line {n} ({range:?}) put the caret at {caret}, on line {:?}",
                lines.iter().position(|(_, _, r)| r.contains(&caret)),
            );
        }
    }

    /// The same field with nothing beside it is laid out as a block, picks up no
    /// IFC offset, and must keep landing where it always did.
    #[test]
    fn a_field_outside_a_text_flow_still_lands_on_its_line() {
        let oninput_id = register_input_handler(InputCallback::new(|_| {}));
        let id: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
        let id_in = id.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            let field = scope.create_element("textarea");
            field.set_attribute(
                "style",
                "width: 340px; padding: 14px 15px; font-family: monospace; font-size: 13.5px;",
            );
            field.set_attribute("rows", "12");
            field.set_attribute("value", VALUE);
            field.set_attribute("data-oninput", &oninput_id.0.to_string());
            root.append_child(&field);
            id_in.set(Some(field.node_id().0));
            root
        });
        app.mount_component(VIEWPORT.0, VIEWPORT.1);
        app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);
        let field = id.get().expect("the field's node id");

        let ((text_x, text_y), lines) = painted_lines(&mut app, field);
        for (n, (top, height, range)) in lines.iter().enumerate() {
            click(&mut app, text_x + 2.0, text_y + top + height / 2.0);
            let caret = app
                .focused_input_state
                .as_ref()
                .expect("the click focused the field")
                .selection
                .head
                .0;
            assert!(
                range.contains(&caret) || (n + 1 == lines.len() && caret == range.end),
                "a click on line {n} ({range:?}) put the caret at {caret}"
            );
        }
    }
}

#[cfg(all(test, any(feature = "windowing", feature = "android")))]
mod android_frame_clock_tests {
    //! A bottom sheet opens on Android.
    //!
    //! The sheet idiom is three always-mounted boxes: a full-screen root whose
    //! `pointer-events` flips, a scrim whose opacity fades in, and a panel
    //! parked below the fold that slides up. Opening one is a style change and
    //! nothing else — which means two of the three properties are transitioned,
    //! and a transitioned property moves only when something turns the frame
    //! clock.
    //!
    //! [`PlatformEvent::AboutToWait`] is that clock, and the Android shell did
    //! not send it. So the tap flipped `pointer-events` — not animatable, so it
    //! applied at once — while the scrim stayed at opacity 0 and the panel
    //! stayed 700px below the window, for ever. The sheet was open, invisible,
    //! and covering the screen: the tap that opened it did nothing visible, and
    //! the next tap anywhere landed on its scrim and closed it again.
    //!
    //! The tap is spelled the way Android spells it — a `MouseDown` and a
    //! `MouseUp` in one batch with nothing in between — because that is the
    //! shape the fault was found in, on a phone, tapping a sort chip.

    // `rsx!` writes absolute `rinch::` paths, and this *is* the rinch crate.
    use super::*;
    use crate as rinch;
    use crate::shell::android_frame;
    use rinch_core::Signal;
    use rinch_macros::rsx;
    use std::time::{Duration, Instant};

    /// A portrait phone at 1x, so physical and layout pixels agree and the
    /// numbers below are the ones a reader can check against the styles.
    const PHYSICAL: (u32, u32) = (393, 852);
    const SCALE: f64 = 1.0;
    const VIEWPORT: (f32, f32) = (393.0, 852.0);

    /// Far enough below the window that the tallest sheet is clear of it. In
    /// pixels, not `100%`: the transition engine drops percentage translations
    /// when it interpolates a transform, and a percentage slide snaps.
    const PARKED_PX: f64 = 700.0;
    const EASE: &str = "220ms cubic-bezier(0, 0, 0.2, 1)";
    /// Long enough for the 220ms slide to finish, with room for a slow runner.
    const SETTLE: Duration = Duration::from_millis(1500);

    fn root_style(open: bool) -> String {
        let taps = if open { "auto" } else { "none" };
        format!(
            "position: absolute; left: 0; top: 0; right: 0; bottom: 0; \
             z-index: 40; pointer-events: {taps};"
        )
    }

    fn scrim_style(open: bool) -> String {
        let opacity = if open { "1" } else { "0" };
        format!(
            "position: absolute; left: 0; top: 0; right: 0; bottom: 0; \
             background: rgba(28, 25, 23, 0.38); opacity: {opacity}; \
             transition: opacity {EASE};"
        )
    }

    fn panel_style(open: bool) -> String {
        let y = if open { 0.0 } else { PARKED_PX };
        format!(
            "position: absolute; left: 0; right: 0; bottom: 0; height: 68%; \
             transform: translateY({y}px); transition: transform {EASE};"
        )
    }

    struct Sheet {
        app: RinchApp,
        trigger: u64,
        scrim: u64,
        panel: u64,
    }

    /// Mount the chip and the sheet it opens, inside the `overflow: hidden`
    /// root a fixed-height app shell is built from.
    fn mount() -> Sheet {
        let open = Signal::new(false);
        let mut app = RinchApp::new(move |__scope: &mut RenderScope| {
            rsx! {
                div {
                    style: "position: relative; overflow: hidden; \
                            width: 393px; height: 852px;",

                    div {
                        class: "trigger",
                        onclick: move || open.set(true),
                        style: "width: 120px; height: 32px;",
                    }

                    div {
                        style: {move || root_style(open.get())},
                        div {
                            class: "scrim",
                            style: {move || scrim_style(open.get())},
                        }
                        div {
                            class: "panel",
                            style: {move || panel_style(open.get())},
                        }
                    }
                }
            }
        });
        app.mount_component(VIEWPORT.0, VIEWPORT.1);
        app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);

        let trigger = by_class(&app, "trigger");
        let scrim = by_class(&app, "scrim");
        let panel = by_class(&app, "panel");
        Sheet {
            app,
            trigger,
            scrim,
            panel,
        }
    }

    fn by_class(app: &RinchApp, class: &str) -> u64 {
        let doc = app.doc.as_ref().expect("document");
        let d = doc.borrow();
        d.tree
            .nodes
            .iter()
            .map(|(id, _)| id)
            .find(|&id| {
                d.tree
                    .get(id)
                    .and_then(|n| n.attributes().get("class"))
                    .is_some_and(|c| c.split_whitespace().any(|c| c == class))
            })
            .unwrap_or_else(|| panic!("no node with class {class:?}"))
    }

    /// The panel's translateY, in pixels: `matrix[5]` is the `f` of the
    /// `[a, b, c, d, e, f]` affine, which is the vertical translation.
    fn panel_y(app: &RinchApp, panel: u64) -> f64 {
        let doc = app.doc.as_ref().expect("document");
        let d = doc.borrow();
        d.tree
            .get(panel)
            .expect("panel")
            .computed_style
            .transform
            .matrix[5]
    }

    /// The resolved `opacity` of a node, which for a transitioned or animated
    /// one is the value the last tick sampled.
    fn opacity_of(app: &RinchApp, node_id: u64) -> f32 {
        let doc = app.doc.as_ref().expect("document");
        let d = doc.borrow();
        d.tree.get(node_id).expect("node").computed_style.opacity
    }

    fn scrim_opacity(app: &RinchApp, scrim: u64) -> f32 {
        opacity_of(app, scrim)
    }

    fn centre(app: &RinchApp, node_id: u64) -> (f32, f32) {
        let doc = app.doc.as_ref().expect("document");
        let d = doc.borrow();
        let n = d.tree.get(node_id).expect("node still in the tree");
        let (x, y, x_w, y_h) = painted_element_box(&d.tree, node_id);
        assert!(
            n.layout.width > 0.0 && n.layout.height > 0.0,
            "node {node_id} has no box to aim at: {:?}",
            n.layout
        );
        (x + x_w / 2.0, y + y_h / 2.0)
    }

    /// One tap, spelled the way `TouchGesture` spells a still finger's lift:
    /// a `MouseDown` and a `MouseUp` pushed into the *same* event batch.
    fn tap(app: &mut RinchApp, x: f32, y: f32) {
        for event in [
            PlatformEvent::MouseDown {
                x,
                y,
                button: MouseButton::Left,
            },
            PlatformEvent::MouseUp {
                x,
                y,
                button: MouseButton::Left,
            },
        ] {
            app.handle_event(event, PHYSICAL, SCALE);
        }
    }

    /// What the Android loop does between polls, run until `done` or `SETTLE`
    /// elapses. `resolve_and_repaint` is the half the loop always had; the
    /// frame pump is the half it was missing.
    ///
    /// Returns how many frames the shell would have presented. Presenting is
    /// what clears `scene_dirty`, so the count is only meaningful if the test
    /// clears it exactly where a present would — which is what the
    /// `scene_dirty = false` below stands in for.
    fn run_frames(app: &mut RinchApp, pump: bool, done: impl Fn(&RinchApp) -> bool) -> usize {
        let deadline = Instant::now() + SETTLE;
        let mut presented = 0;
        while Instant::now() < deadline {
            let (pending, paint) = if pump {
                let frame = android_frame::pump_frame(app, PHYSICAL, SCALE);
                (frame.pending_layout, frame.needs_paint)
            } else {
                (app.has_pending_layout(), false)
            };
            if pending {
                app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);
            }
            if pending || paint {
                app.scene_dirty = false;
                presented += 1;
            }
            if done(app) {
                return presented;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        presented
    }

    /// The fault this module exists for: a tap on the chip opens the sheet, and
    /// the sheet arrives on screen.
    #[test]
    fn a_tap_opens_the_sheet_and_the_frame_clock_slides_it_into_place() {
        let mut sheet = mount();
        assert_eq!(
            panel_y(&sheet.app, sheet.panel),
            PARKED_PX,
            "the sheet starts parked below the fold"
        );

        let (x, y) = centre(&sheet.app, sheet.trigger);
        tap(&mut sheet.app, x, y);

        // The tap alone does not move it: the style change *starts* the
        // transition, and a transition's first sample is its old value.
        assert_eq!(
            panel_y(&sheet.app, sheet.panel),
            PARKED_PX,
            "the tap starts the slide; it does not finish it"
        );

        let panel = sheet.panel;
        run_frames(&mut sheet.app, true, move |app| panel_y(app, panel) == 0.0);

        assert_eq!(
            panel_y(&sheet.app, sheet.panel),
            0.0,
            "the sheet must reach its open position — a sheet that never leaves \
             the fold is an invisible, pointer-active screen cover"
        );
        assert!(
            (scrim_opacity(&sheet.app, sheet.scrim) - 1.0).abs() < 0.01,
            "and the scrim must reach full opacity, got {}",
            scrim_opacity(&sheet.app, sheet.scrim)
        );
    }

    /// Why the loop turns the frame clock, kept as an executable statement
    /// rather than a comment: take the pump away and the sheet never moves,
    /// however many frames are painted and however long is waited.
    #[test]
    fn without_the_frame_clock_the_sheet_stays_parked_for_ever() {
        let mut sheet = mount();
        let (x, y) = centre(&sheet.app, sheet.trigger);
        tap(&mut sheet.app, x, y);

        run_frames(&mut sheet.app, false, |_| false);

        assert_eq!(
            panel_y(&sheet.app, sheet.panel),
            PARKED_PX,
            "with no clock the transition is sampled once, at its old value, \
             and stays there"
        );
        assert_eq!(
            scrim_opacity(&sheet.app, sheet.scrim),
            0.0,
            "and so does the scrim's opacity"
        );
    }

    /// The tick that *finishes* the slide has to be presented too — and on a
    /// phone it is usually the only tick there is.
    ///
    /// The first paint after the tap is not free: on the handset this was found
    /// on it takes around 300ms, against a 220ms slide. So by the time the loop
    /// comes back round, one tick completes the whole transition — and
    /// `tick_transitions` answers "is anything *still* running", which on that
    /// tick is no. Gate the repaint on that answer and the one frame that ever
    /// had the sheet in it is the one frame that is dropped: the surface keeps
    /// showing the parked sheet until something unrelated forces a present.
    #[test]
    fn the_tick_that_finishes_the_slide_asks_to_be_presented() {
        let mut sheet = mount();
        let (x, y) = centre(&sheet.app, sheet.trigger);
        tap(&mut sheet.app, x, y);

        // The frame the tap dirtied, presented — and the present is slow.
        let frame = android_frame::pump_frame(&mut sheet.app, PHYSICAL, SCALE);
        if frame.pending_layout {
            sheet.app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);
        }
        sheet.app.scene_dirty = false;
        std::thread::sleep(Duration::from_millis(320));

        // One tick, and it is the one that completes the slide.
        let frame = android_frame::pump_frame(&mut sheet.app, PHYSICAL, SCALE);
        assert_eq!(
            panel_y(&sheet.app, sheet.panel),
            0.0,
            "the tick applied the transition's end value"
        );
        assert!(
            frame.needs_paint,
            "and the frame it applied it in has to reach the glass — this is \
             the only frame the sheet was ever in"
        );
    }

    /// **The redraw that latches**, and the proof it is reachable rather than
    /// theoretical.
    ///
    /// `run_loop` dispatches a pending `WindowFocus` from the block
    /// *immediately above* its `surface.is_none()` bail — deliberately, so a
    /// blur is not deferred past the regain that follows it — and
    /// `MainEvent::LostFocus` arrives in the same `poll_events` as the
    /// `TerminateWindow` that drops the surface. So whatever this dispatch
    /// returns is applied on the very iteration that then bails, and
    /// `AppAction::RequestRedraw` sets a `REDRAW_PENDING` whose only clear is
    /// the `swap(false)` *below* that bail.
    ///
    /// That is the whole reachability argument for the surfaceless spin, and
    /// this is the one link in it that a host test can hold: does losing
    /// window focus actually ask for a redraw? It does, and it must keep
    /// doing so — the blurred widget has a caret to hide. So the flag is not
    /// the thing to fix; the loop pacing itself on a flag it cannot clear is.
    /// See `android_frame::poll_timeout`'s `has_surface` gate.
    #[test]
    fn losing_window_focus_asks_for_a_redraw() {
        let mut sheet = mount();
        // Focused is the starting state, so this is a real change.
        let actions = sheet
            .app
            .handle_event(PlatformEvent::WindowFocus(false), PHYSICAL, SCALE);
        assert!(
            actions
                .iter()
                .any(|a| matches!(a, AppAction::RequestRedraw)),
            "a blur repaints — and on Android it does so from above the \
             no-surface bail, on the iteration the surface goes away, which \
             is how the redraw flag latches with nothing able to clear it"
        );
    }

    /// **Which state decides how long the loop sleeps**, tested in both
    /// directions on one slide.
    ///
    /// Card K37 replaced the loop's flat `poll_events(Some(16ms))` with a
    /// question — is this iteration presenting a frame? — and the answer picks
    /// between "come back at the display's next deadline" and "sleep until
    /// something happens". Both wrong answers are bugs with a history in this
    /// module. Answer "no" while a transition is running and the loop sleeps
    /// through the rest of the slide: that is K23's fault, an invisible
    /// pointer-active sheet, arrived at from the other end. Answer "yes" once
    /// nothing is running and the loop spins, which is the same phone with a
    /// hot back and a flat battery.
    ///
    /// So this drives the sheet the way the shell does and checks the pacing
    /// decision at every step: paced for every frame the sheet moves in,
    /// *including the one that finishes it*, and idle on the first frame after
    /// it has settled and not before.
    #[test]
    fn the_loop_is_paced_while_the_sheet_slides_and_idles_the_moment_it_stops() {
        /// One frame at 60Hz. The real loop reads this from the display; the
        /// value only has to be some frame interval for the assertions below.
        const FRAME: Duration = Duration::from_nanos(16_666_667);

        let mut sheet = mount();
        let (x, y) = centre(&sheet.app, sheet.trigger);
        tap(&mut sheet.app, x, y);

        let mut paced = 0usize;
        let mut went_idle = false;
        let deadline = Instant::now() + SETTLE;
        while Instant::now() < deadline {
            let frame = android_frame::pump_frame(&mut sheet.app, PHYSICAL, SCALE);
            // What the shell's `presented` is: the paint happened, so the
            // surface blocked and the frame reached the glass.
            let presented = frame.pending_layout || frame.needs_paint;
            if frame.pending_layout {
                sheet.app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);
            }
            sheet.app.scene_dirty = false;

            // `spent` is zero and `wake_pending` false so that the assertion
            // is about the *decision*, not about arithmetic already covered by
            // `android_frame::pacing_tests`.
            let wait =
                android_frame::poll_timeout(true, presented, false, Duration::ZERO, FRAME, None);

            if presented {
                assert!(
                    wait.is_some(),
                    "a frame the sheet moved in must be followed by another at \
                     the display's next deadline — an animating loop that waits \
                     for an event waits for the tap that was meant to happen \
                     *after* the sheet arrived"
                );
                paced += 1;
                std::thread::sleep(Duration::from_millis(8));
                continue;
            }

            // Nothing left to present. This is the first such frame, so the
            // slide must already be over — a loop that idles mid-transition is
            // the K23 fault with a new cause.
            assert_eq!(
                panel_y(&sheet.app, sheet.panel),
                0.0,
                "the loop went idle while the sheet was still at \
                 {}px — it would have stayed there",
                panel_y(&sheet.app, sheet.panel)
            );
            assert_eq!(
                wait, None,
                "and with the slide finished the loop must sleep on the \
                 looper, not on a timer: every wake on a still screen is \
                 battery spent asking a question whose answer is no"
            );
            went_idle = true;
            break;
        }

        assert!(
            went_idle,
            "the loop never stopped asking for frames — after {SETTLE:?} of a \
             220ms slide it is not animating, it is spinning"
        );
        assert!(
            paced > 1,
            "a 220ms slide is many frames and every one of them has to be \
             paced; only {paced} were"
        );
    }

    /// The other half of turning the clock: the frames it moves the sheet in
    /// have to reach the screen.
    ///
    /// A transition on a paint-only property marks its node `PAINT`-dirty and
    /// nothing else, so the loop's three standing reasons to present — pending
    /// layout, a requested redraw, scroll momentum — are all false while a
    /// sheet slides. The sheet then moves in the tree and not on the glass:
    /// the surface keeps the frame from before the tap until something
    /// unrelated forces a present, which is the *next* tap, by which time it is
    /// landing on a sheet that is logically already open.
    #[test]
    fn every_frame_the_sheet_moves_in_asks_to_be_presented() {
        let mut sheet = mount();
        let (x, y) = centre(&sheet.app, sheet.trigger);
        tap(&mut sheet.app, x, y);

        let panel = sheet.panel;
        let presented = run_frames(&mut sheet.app, true, move |app| panel_y(app, panel) == 0.0);

        assert_eq!(panel_y(&sheet.app, sheet.panel), 0.0, "the slide finished");
        assert!(
            presented > 1,
            "a 220ms slide is many frames and every one of them has to be \
             presented; only {presented} asked to be"
        );
    }

    // ── The animation half of the same guard ─────────────────────────────────

    /// A `@keyframes` animation, started by the tap the way the sheet is.
    ///
    /// `fill-mode` is left at its default `none` on purpose. That is what makes
    /// the last tick a *completing* tick: `Animation::is_filling` is false, so
    /// the animation stops counting as running — it moves to
    /// `finished_animations` as a settled marker (#783) — and
    /// `tick_animations` reports `any_active = false` for the very tick that
    /// ended it.
    const RISE_CSS: &str = r#"
        @keyframes k24-rise {
            from { opacity: 0.1; }
            to   { opacity: 0.9; }
        }
        .rising {
            animation: k24-rise 220ms linear;
        }
    "#;

    struct Riser {
        app: RinchApp,
        trigger: u64,
    }

    /// A chip that, when tapped, hands a box the class that animates it.
    fn mount_riser() -> Riser {
        let running = Signal::new(false);
        let mut app = RinchApp::new(move |__scope: &mut RenderScope| {
            rsx! {
                div {
                    style: "position: relative; overflow: hidden; \
                            width: 393px; height: 852px;",

                    style { {RISE_CSS} }

                    div {
                        class: "trigger",
                        onclick: move || running.set(true),
                        style: "width: 120px; height: 32px;",
                    }

                    div {
                        class: {move || if running.get() { "riser rising" } else { "riser" }},
                        style: "width: 120px; height: 120px; background: #444;",
                    }
                }
            }
        });
        app.mount_component(VIEWPORT.0, VIEWPORT.1);
        app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);

        let trigger = by_class(&app, "trigger");
        Riser { app, trigger }
    }

    /// Animations a tick can still move. Not the map's length: a finished
    /// one is kept there as a settled marker (#783), and a paused one too.
    fn running_animations(app: &RinchApp) -> usize {
        let doc = app.doc.as_ref().expect("document");
        let d = doc.borrow();
        d.tree
            .animations
            .active_animations
            .values()
            .flatten()
            .filter(|a| !a.is_paused() && !a.settled)
            .count()
    }

    /// The same fault as `the_tick_that_finishes_the_slide_asks_to_be_presented`,
    /// on the other half of the clock.
    ///
    /// `tick_animations` answers exactly the question `tick_transitions` did —
    /// "is anything *still* running" — and answers it `false` on the tick that
    /// ends an animation, after that tick has already changed what the element
    /// looks like. K23's `had_running` guard was written to cover both, because
    /// it asks "was there anything to tick" instead, but only the transition
    /// half had a test. This is the animation half.
    ///
    /// It matters more than it looks on Android, and card K24 is why: the first
    /// paint after a tap on the moto g stylus 5G took about 320ms against this
    /// 220ms animation, so the tick that ends it was the only tick it ever got.
    /// Even now that the same frame is nearer 60ms, an animation shorter than
    /// two frames still lands entirely on its completing tick, and dropping
    /// that frame means it never appears at all.
    #[test]
    fn the_tick_that_finishes_an_animation_asks_to_be_presented() {
        let mut riser = mount_riser();
        let (x, y) = centre(&riser.app, riser.trigger);
        tap(&mut riser.app, x, y);

        // The frame the tap dirtied, presented — and the present is slow.
        let frame = android_frame::pump_frame(&mut riser.app, PHYSICAL, SCALE);
        if frame.pending_layout {
            riser.app.resolve_and_repaint(VIEWPORT.0, VIEWPORT.1);
        }
        assert_eq!(
            running_animations(&riser.app),
            1,
            "the tap has to have started the animation, or the rest of this \
             test proves nothing about it"
        );
        riser.app.scene_dirty = false;
        std::thread::sleep(Duration::from_millis(320));

        // One tick, and it is the one that ends the animation.
        let frame = android_frame::pump_frame(&mut riser.app, PHYSICAL, SCALE);
        assert_eq!(
            running_animations(&riser.app),
            0,
            "this tick has to be the one that finished it — that is the whole \
             shape being tested"
        );
        assert!(
            frame.needs_paint,
            "and the frame that finished it has to reach the glass: the \
             element looks different now than in the frame before, and no \
             later tick will ever say so"
        );
    }

    /// The animation, driven through the pump the way the loop drives it, ends
    /// where the keyframes say — and asks to be presented more than once when
    /// the frames are fast enough for there to be more than one.
    #[test]
    fn the_frame_clock_runs_an_animation_to_its_end() {
        let mut riser = mount_riser();
        let (x, y) = centre(&riser.app, riser.trigger);
        tap(&mut riser.app, x, y);

        // "Nothing is running" is also the state *before* the tap's style
        // change has been resolved, so it cannot be the stop condition on its
        // own — the loop would return on its first pass having watched
        // nothing. Latch the start first; the transition half gets this for
        // free because its stop value (`panel_y == 0`) is not its start value.
        let seen = std::cell::Cell::new((false, false));
        let presented = run_frames(&mut riser.app, true, |app| {
            let (mut started, mut moved) = seen.get();
            if running_animations(app) > 0 {
                started = true;
                // The animation runs `opacity` from 0.1 to 0.9, so any sample
                // of it is below the 1.0 the class alone would give.
                moved |= opacity_of(app, by_class(app, "riser")) < 1.0;
            }
            seen.set((started, moved));
            started && running_animations(app) == 0
        });
        let (started, moved) = seen.get();

        assert!(started, "the tap has to have started the animation");
        assert!(
            moved,
            "and the animation has to have been sampled onto the element — an \
             animation that registers and expires without ever changing what \
             the element looks like is the fault this test exists for"
        );
        assert_eq!(
            running_animations(&riser.app),
            0,
            "the animation has to have finished inside {SETTLE:?}"
        );
        assert!(
            presented > 1,
            "a 220ms animation is many frames and every one of them has to be \
             presented; only {presented} asked to be"
        );
    }

    /// And the reason the loop turns the clock at all, stated for animations
    /// the way it already is for transitions: take the pump away and the
    /// animation never runs, however many frames are painted.
    #[test]
    fn without_the_frame_clock_an_animation_never_runs() {
        let mut riser = mount_riser();
        let (x, y) = centre(&riser.app, riser.trigger);
        tap(&mut riser.app, x, y);

        run_frames(&mut riser.app, false, |_| false);

        assert_eq!(
            running_animations(&riser.app),
            1,
            "with no clock the animation is registered and never advanced, so \
             it is still sitting there after {SETTLE:?}"
        );
    }
}

/// An image that finishes decoding while the app is idle has to reach the
/// screen it was idle on.
///
/// The decoding thread cannot know which nodes carry that `src` — working that
/// out is `drain_pending_images`'s job, and it runs inside layout. So every
/// gate of the form "nothing is dirty, skip the frame" also skips the one thing
/// that would have discovered there was work, and the picture never arrives:
/// not late, *never*, until something unrelated happens to redraw the screen.
/// `RinchApp` has exactly two such gates — [`RinchApp::has_dirty_nodes`] (the
/// `AboutToWait` frame clock, `RinchContext::update`, `needs_update`) and
/// [`RinchApp::has_pending_layout`] (the desktop paint preamble and wake, the
/// Android loop) — and both are checked here, along with the thing they exist
/// to buy: the box actually growing to the decoded bitmap.
#[cfg(test)]
mod pending_image_tests {
    use super::*;
    use rinch_core::image::{ImageLoadResult, ImageLoader};
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::Duration;

    /// A 3x2 opaque-red PNG, inline so the test needs neither a fixture file
    /// nor an encoder dependency.
    const RED_3X2_PNG: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x02, 0x08, 0x06, 0x00, 0x00, 0x00, 0x9d,
        0x74, 0x66, 0x1a, 0x00, 0x00, 0x00, 0x11, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0xf8,
        0xcf, 0xc0, 0xf0, 0x1f, 0x86, 0x19, 0x90, 0x39, 0x00, 0x9b, 0x7e, 0x0b, 0xf5, 0x0f, 0x5f,
        0x26, 0x22, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    /// The same bitmap as a `data:` URI, which is decoded synchronously into
    /// the cache and never goes near the pending queue.
    const RED_3X2_DATA_URI: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAMAAAACCAYAAACddGYaAAAAEUlEQVR42mP4z8DwH4YZkDkAm34L9Q9fJiIAAAAASUVORK5CYII=";

    /// A loader that parks its decode thread until the test lets it go. The
    /// window between "the app settled and went idle" and "the decode landed"
    /// is then the test's to control, instead of a race with a thread spawn.
    struct GatedLoader {
        gate: Arc<(Mutex<bool>, Condvar)>,
    }

    impl ImageLoader for GatedLoader {
        fn load(&self, _src: &str) -> ImageLoadResult {
            let (lock, cv) = &*self.gate;
            let mut open = lock.lock().unwrap_or_else(|e| e.into_inner());
            while !*open {
                open = cv.wait(open).unwrap_or_else(|e| e.into_inner());
            }
            ImageLoadResult::Loaded(RED_3X2_PNG.to_vec())
        }
    }

    fn img_box(app: &RinchApp, img: &NodeHandle) -> (f32, f32) {
        let doc = app.doc.as_ref().expect("mounted");
        let d = doc.borrow();
        let n = d
            .tree
            .nodes
            .get(img.node_id().0)
            .expect("img still in the tree");
        (n.layout.width, n.layout.height)
    }

    #[test]
    fn a_decode_landing_on_an_idle_app_reaches_the_box() {
        let captured: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
        let captured_in = captured.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            let img = scope.create_element("img");
            root.append_child(&img);
            *captured_in.borrow_mut() = Some(img);
            root
        });
        app.mount_component(800.0, 600.0);

        // Swap in the gated loader before the `src` that triggers the load.
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        {
            let doc = app.doc.as_ref().expect("mounted");
            doc.borrow_mut().tree.image_loader = Some(Arc::new(GatedLoader { gate: gate.clone() }));
        }

        let img = captured.borrow().clone().expect("img captured at mount");
        img.set_attribute("src", "gated://red.png");

        // Settle, the way an app that sets a `src` and then sits still settles:
        // the load is requested, the tree goes clean, the frame loop sleeps.
        for _ in 0..8 {
            if !app.has_pending_layout() {
                break;
            }
            app.resolve_and_repaint(800.0, 600.0);
        }
        assert!(
            !app.has_pending_layout() && !app.has_dirty_nodes(),
            "the app has to actually be idle for this test to mean anything"
        );
        assert_eq!(
            img_box(&app, &img),
            (0.0, 0.0),
            "no pixels yet, so no box yet"
        );

        // The decode lands. Nothing else happens — no input, no signal write.
        {
            let (lock, cv) = &*gate;
            *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
            cv.notify_all();
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while !app.has_pending_images() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            app.has_pending_images(),
            "the decode never reached the queue"
        );

        assert!(
            app.has_pending_layout(),
            "the desktop paint preamble / wake and the Android loop gate on this \
             — without it the frame loop goes back to sleep for ever"
        );
        assert!(
            app.has_dirty_nodes(),
            "the AboutToWait frame clock and RinchContext::update gate on this \
             one instead — it is a different predicate and needs its own answer"
        );

        // And the resolve those gates ask for is the one that gives the `<img>`
        // the intrinsic size it was created without.
        app.resolve_and_repaint(800.0, 600.0);
        assert_eq!(
            img_box(&app, &img),
            (3.0, 2.0),
            "the decoded bitmap's size must reach the box"
        );

        // Drained: this costs one frame, not every frame from here on.
        assert!(!app.has_pending_images());
    }

    /// A `background-image` decode changes no box — `drain_pending_images`
    /// reports it as *not* needing a Taffy recompute — but its users' pixels did
    /// change, so they have to be in the dirty region the next paint clears, or
    /// the software renderer's dirty-region path repaints some other node's rect
    /// and skips the freshly decoded background entirely.
    #[test]
    fn a_background_image_decode_marks_its_users_paint_dirty() {
        let captured: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
        let captured_in = captured.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute("style", "width: 50px; height: 50px");
            *captured_in.borrow_mut() = Some(root.clone());
            root
        });
        app.mount_component(800.0, 600.0);

        // Swap the loader in before the style that triggers the load, so the
        // default `FileImageLoader` never gets a chance to fail it first.
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        {
            let doc = app.doc.as_ref().expect("mounted");
            doc.borrow_mut().tree.image_loader = Some(Arc::new(GatedLoader { gate: gate.clone() }));
        }
        captured
            .borrow()
            .clone()
            .expect("root captured at mount")
            .set_attribute(
                "style",
                "width: 50px; height: 50px; background-image: url(gated://bg.png)",
            );
        for _ in 0..8 {
            if !app.has_pending_layout() {
                break;
            }
            app.resolve_and_repaint(800.0, 600.0);
        }

        // A paint consumes the dirty region, so drop what the settle frames
        // left behind: what the decode adds has to stand on its own.
        {
            let doc = app.doc.as_ref().expect("mounted");
            doc.borrow_mut().tree.damage.paint_dirty_nodes.clear();
        }

        {
            let (lock, cv) = &*gate;
            *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
            cv.notify_all();
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while !app.has_pending_images() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            app.has_pending_images(),
            "the background-image decode never reached the queue"
        );

        app.resolve_and_repaint(800.0, 600.0);
        assert!(!app.has_pending_images(), "drained");

        let bg_id = captured
            .borrow()
            .clone()
            .expect("root captured at mount")
            .node_id()
            .0;
        let doc = app.doc.as_ref().expect("mounted");
        let d = doc.borrow();
        assert!(
            d.tree.damage.paint_dirty_nodes.contains(&bg_id),
            "the background's own node must be in the region the next paint \
             clears, or the dirty-region path repaints around it"
        );
    }

    /// The synchronous path this is measured against: a `data:` URI is decoded
    /// straight into the cache, so the `<img>` is sized on its first layout.
    /// Both paths set the same Taffy node context — the asynchronous one just
    /// does it after the inline boxes have already been measured, which is the
    /// whole difficulty.
    #[test]
    fn a_data_uri_is_sized_on_the_first_layout() {
        let captured: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
        let captured_in = captured.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            let img = scope.create_element("img");
            img.set_attribute("src", RED_3X2_DATA_URI);
            root.append_child(&img);
            *captured_in.borrow_mut() = Some(img);
            root
        });
        app.mount_component(800.0, 600.0);
        app.resolve_and_repaint(800.0, 600.0);

        let img = captured.borrow().clone().expect("img captured at mount");
        assert_eq!(img_box(&app, &img), (3.0, 2.0));
        assert!(
            !app.has_pending_images(),
            "a data: URI never goes near the pending queue"
        );
    }

    /// A picture whose bytes arrive after it was first asked for: the app's
    /// scheme loader said "not here", the app went idle, and
    /// `rinch::image::reload_image` is all that happens next. The two idle
    /// gates have to come round to it exactly as they do for a decode, or the
    /// reload sits queued behind a frame loop that is asleep.
    #[test]
    fn a_reload_of_a_missed_source_on_an_idle_app_reaches_the_box() {
        let held: Arc<Mutex<Option<Vec<u8>>>> = Arc::new(Mutex::new(None));
        let held_in = held.clone();
        crate::image::register_image_scheme("app-idle-reload", move |src: &str| {
            match held_in.lock().unwrap_or_else(|e| e.into_inner()).clone() {
                Some(bytes) => ImageLoadResult::Loaded(bytes),
                None => ImageLoadResult::Failed(format!("{src} is not here yet")),
            }
        });

        let captured: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
        let captured_in = captured.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            let img = scope.create_element("img");
            img.set_attribute("src", "app-idle-reload:picture");
            root.append_child(&img);
            *captured_in.borrow_mut() = Some(img);
            root
        });
        app.mount_component(800.0, 600.0);
        let img = captured.borrow().clone().expect("img captured at mount");

        // The miss lands and is drained; then the app is idle with an empty box.
        let failed = |app: &RinchApp| {
            let doc = app.doc.as_ref().expect("mounted");
            doc.borrow()
                .tree
                .image_cache
                .is_failed("app-idle-reload:picture")
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        while !failed(&app) && Instant::now() < deadline {
            app.resolve_and_repaint(800.0, 600.0);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            failed(&app),
            "the scheme loader's miss is what the cache holds"
        );
        for _ in 0..8 {
            if !app.has_pending_layout() {
                break;
            }
            app.resolve_and_repaint(800.0, 600.0);
        }
        assert!(!app.has_pending_layout() && !app.has_dirty_nodes());
        assert_eq!(img_box(&app, &img), (0.0, 0.0));

        // The bytes arrive and the app says so.
        *held.lock().unwrap_or_else(|e| e.into_inner()) = Some(RED_3X2_PNG.to_vec());
        crate::image::reload_image("app-idle-reload:picture");
        assert!(app.has_pending_layout(), "the paint preamble's gate");
        assert!(app.has_dirty_nodes(), "the frame clock's gate");

        let deadline = Instant::now() + Duration::from_secs(10);
        while img_box(&app, &img) != (3.0, 2.0) && Instant::now() < deadline {
            app.resolve_and_repaint(800.0, 600.0);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(img_box(&app, &img), (3.0, 2.0));
    }

    /// Issue #1493: a reload asked for by one document's picture leaves every
    /// other document asleep. `reload_image` reaches every live document in
    /// the process, and it used to queue the source for each of them, so an
    /// idle app that never named it laid itself out and asked for a redraw at
    /// its next `AboutToWait`, to find nothing to reload. Under `cargo test`
    /// that was the `paused_animation_frames_tests` flake: another test's
    /// reload, on another thread, landing between two idle frames.
    #[test]
    fn a_reload_of_another_documents_picture_asks_an_idle_app_for_no_frame() {
        crate::image::register_image_scheme("app-1493-reload", |src: &str| {
            ImageLoadResult::Failed(format!("{src} is not here yet"))
        });
        let mut holder = RinchApp::new(|scope: &mut RenderScope| {
            let root = scope.create_element("div");
            let img = scope.create_element("img");
            img.set_attribute("src", "app-1493-reload:picture");
            root.append_child(&img);
            root
        });
        holder.mount_component(800.0, 600.0);
        let failed = |app: &RinchApp| {
            app.doc
                .as_ref()
                .expect("mounted")
                .borrow()
                .tree
                .image_cache
                .is_failed("app-1493-reload:picture")
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        while !failed(&holder) && Instant::now() < deadline {
            holder.resolve_and_repaint(800.0, 600.0);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(failed(&holder), "precondition: the miss is cached");

        let mut idle = RinchApp::new(|scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_text("no pictures here");
            root
        });
        idle.mount_component(800.0, 600.0);
        for _ in 0..4 {
            idle.resolve_and_repaint(800.0, 600.0);
        }
        let about_to_wait = |app: &mut RinchApp| {
            app.handle_event(PlatformEvent::AboutToWait, (800, 600), 1.0)
                .contains(&AppAction::RequestRedraw)
        };
        assert!(!about_to_wait(&mut idle), "precondition: idle");

        crate::image::reload_image("app-1493-reload:picture");
        assert!(
            holder.has_dirty_nodes(),
            "control: the app showing the picture is told"
        );
        assert!(
            !idle.has_dirty_nodes() && !idle.has_pending_layout(),
            "an app that never named the source has nothing to do"
        );
        assert!(
            !about_to_wait(&mut idle),
            "so its frame clock asks for no frame"
        );
    }
}

#[cfg(test)]
mod click_context_bounds_tests {
    use super::*;
    use std::cell::Cell;

    // #203. The element bounds a click handler reads must be the bounds the
    // element is *painted* at — that is what `getBoundingClientRect` gives the
    // same field on rinch-web, and what `Drag::percent()` divides the pointer
    // position by. The walk these tests replaced summed `layout.x`/`layout.y`
    // up the parent chain with no transform composition and no `position:
    // fixed` exception.
    //
    // Every expected box below is hand-computed from the CSS transform, not
    // from a geometry helper. Each test also states the box the old walk
    // reported, and asserts it is not the answer — the two overlap, so a
    // positive assertion alone would survive the regression.

    type Seen = Rc<Cell<Option<events::ClickContext>>>;

    /// Mount `800x600` of `position: relative` root holding one `outer_style`
    /// box with one `data-rid` `target_style` box inside it. The handler
    /// records the `ClickContext` it was given.
    fn app_with_target(
        outer_style: &'static str,
        target_style: &'static str,
        seen: Seen,
    ) -> RinchApp {
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute("style", "position: relative; width: 800px; height: 600px");
            let outer = scope.create_element("div");
            outer.set_attribute("style", outer_style);
            let target = scope.create_element("div");
            target.set_attribute("style", target_style);
            let seen = seen.clone();
            let handler_id = events::register_handler(Rc::new(move || {
                seen.set(Some(events::get_click_context()));
            }));
            target.set_attribute("data-rid", &handler_id.0.to_string());
            outer.append_child(&target);
            root.append_child(&outer);
            root
        });
        app.mount_component(800.0, 600.0);
        app
    }

    fn click(app: &mut RinchApp, x: f32, y: f32) {
        app.handle_event(
            PlatformEvent::MouseDown {
                x,
                y,
                button: MouseButton::Left,
            },
            (800, 600),
            1.0,
        );
    }

    fn element_box(ctx: events::ClickContext) -> (f32, f32, f32, f32) {
        (
            ctx.element_x,
            ctx.element_y,
            ctx.element_width,
            ctx.element_height,
        )
    }

    /// The headline case: a slider inside the `left/top: 50%` +
    /// `translate(-50%, -50%)` centring idiom. `Drag::percent()` snapshots
    /// `element_x`/`element_width` and thereafter divides raw pointer
    /// coordinates by them, so an untransformed box made every drag inside a
    /// centred modal read the wrong value — while the same markup works in the
    /// browser, where the field comes from `getBoundingClientRect`.
    #[test]
    fn slider_in_a_translated_modal_reports_the_painted_percentage() {
        let seen: Seen = Rc::new(Cell::new(None));
        // Modal layout box (400,300)-(800,500); translate(-50%,-50%) of its own
        // 400x200 paints it at (200,200)-(600,400).
        // Track layout box (400,380)-(800,400); painted (200,280)-(600,300).
        let mut app = app_with_target(
            "position: absolute; left: 50%; top: 50%; \
             transform: translate(-50%, -50%); width: 400px; height: 200px",
            "position: absolute; left: 0; top: 80px; width: 400px; height: 20px",
            seen.clone(),
        );

        // 25% along the *painted* track: 200 + 0.25 * 400 = 300.
        click(&mut app, 300.0, 290.0);
        let ctx = seen.get().expect("the painted track must take the click");
        assert_eq!(
            element_box(ctx),
            (200.0, 280.0, 400.0, 20.0),
            "the track's element box is where it is painted"
        );
        assert!(
            (ctx.percent_x() - 0.25).abs() < 1e-4,
            "percent_x was {}, not 0.25",
            ctx.percent_x()
        );

        // The old walk reported the untransformed box (400,380,400,20), which
        // would have made this same click read 0.0 (clamped from -0.25).
        assert_ne!(
            ctx.element_x, 400.0,
            "the untransformed layout origin must not be reported"
        );
        // And 25% along that box is not even on the track any more.
        seen.set(None);
        click(&mut app, 500.0, 390.0);
        assert!(
            seen.get().is_none(),
            "the untransformed 25% point is outside the painted track"
        );
    }

    /// A `scale()` ancestor fails differently from a translate: it changes the
    /// painted *width*, so a walk that merely offset the layout box would still
    /// divide by the wrong denominator.
    #[test]
    fn slider_in_a_scaled_container_reports_the_scaled_box() {
        let seen: Seen = Rc::new(Cell::new(None));
        // Zoom box at (100,50), scaled x2 about its own top-left corner.
        // Track layout box (120,80)-(220,90) → painted (140,110)-(340,130).
        let mut app = app_with_target(
            "position: absolute; left: 100px; top: 50px; width: 300px; height: 200px; \
             transform: scale(2); transform-origin: 0 0",
            "position: absolute; left: 20px; top: 30px; width: 100px; height: 10px",
            seen.clone(),
        );

        // 25% along the painted track: 140 + 0.25 * 200 = 190.
        click(&mut app, 190.0, 120.0);
        let ctx = seen.get().expect("the painted track must take the click");
        assert_eq!(
            element_box(ctx),
            (140.0, 110.0, 200.0, 20.0),
            "a scaled element is painted at twice its layout size"
        );
        assert!(
            (ctx.percent_x() - 0.25).abs() < 1e-4,
            "percent_x was {}, not 0.25",
            ctx.percent_x()
        );
        // The old walk reported (120,80,100,10) — same click, 0.70.
        assert_ne!(
            ctx.element_width, 100.0,
            "the painted width is 200, not 100"
        );
    }

    /// The `Fixed` exception this site never had. A `position: fixed` box is
    /// viewport-relative — paint gives its entry zeroed offsets wherever it is
    /// hoisted to (#545) — but the walk summed those offsets anyway, so
    /// a fixed overlay inside any offset container reported a box displaced by
    /// the container's position (and, in a scroller, one that drifted as the
    /// container scrolled).
    #[test]
    fn a_fixed_overlay_reports_its_viewport_box() {
        let seen: Seen = Rc::new(Cell::new(None));
        // The fixed box's viewport rect is (40,60)-(160,110) whatever the
        // container does; the old walk added (250,150) and reported (290,210).
        let mut app = app_with_target(
            "position: absolute; left: 250px; top: 150px; width: 300px; height: 200px",
            "position: fixed; left: 40px; top: 60px; width: 120px; height: 50px; z-index: 5",
            seen.clone(),
        );

        click(&mut app, 100.0, 85.0);
        let ctx = seen.get().expect("the fixed overlay must take the click");
        assert_eq!(
            element_box(ctx),
            (40.0, 60.0, 120.0, 50.0),
            "a fixed box's element rect is its viewport rect"
        );
        assert!(
            (ctx.percent_x() - 0.5).abs() < 1e-4,
            "percent_x was {}, not 0.5",
            ctx.percent_x()
        );
        assert_ne!(
            (ctx.element_x, ctx.element_y),
            (290.0, 210.0),
            "the container's offset must not be summed into a fixed box"
        );
    }
}

#[cfg(test)]
mod transform_aware_walk_tests {
    use super::*;
    use rinch_core::events::{InputCallback, register_input_handler};
    use std::cell::Cell;

    // #203 PR2. The eleven auxiliary walks that still summed `layout.x`/
    // `layout.y` up the parent chain after PR1 converted the click path. Every
    // expected rect below is hand-computed from the CSS — the transform, the
    // `position: fixed` hoist — never read back out of a geometry helper, and
    // every test also names the box the old walk produced and asserts it is not
    // the answer. The two boxes overlap in most of these fixtures, so a
    // positive assertion on its own would survive the regression.

    type Seen = Rc<Cell<Option<events::ClickContext>>>;

    fn key(app: &mut RinchApp, key: KeyCode) {
        app.handle_event(
            PlatformEvent::KeyDown {
                key,
                logical_key: None,
                text: None,
                modifiers: Modifiers::default(),
                repeat: KeyRepeat::Unknown,
            },
            (800, 600),
            1.0,
        );
        app.handle_event(
            PlatformEvent::KeyUp {
                key,
                logical_key: None,
                modifiers: Modifiers::default(),
            },
            (800, 600),
            1.0,
        );
    }

    fn mouse(app: &mut RinchApp, event: PlatformEvent) {
        app.handle_event(event, (800, 600), 1.0);
    }

    fn down(x: f32, y: f32, button: MouseButton) -> PlatformEvent {
        PlatformEvent::MouseDown { x, y, button }
    }

    fn element_box(ctx: events::ClickContext) -> (f32, f32, f32, f32) {
        (
            ctx.element_x,
            ctx.element_y,
            ctx.element_width,
            ctx.element_height,
        )
    }

    /// The inconsistency PR1 knowingly left: a mouse press reported the painted
    /// box while `activate_focused_node` synthesised its `ClickContext` from an
    /// untransformed sum, so Enter on a transformed element handed the *same*
    /// handler a different rect than a click on it — and `Drag::percent()`
    /// started from the keyboard measured against a box nobody can see.
    #[test]
    fn keyboard_activation_reports_the_same_box_a_click_does() {
        let seen: Seen = Rc::new(Cell::new(None));
        let seen_in = seen.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute("style", "position: relative; width: 800px; height: 600px");
            // Zoom box at (100,50) doubled about its own top-left; the target's
            // layout box is (140,90)-(240,130), painted (180,130)-(380,210).
            let zoom = scope.create_element("div");
            zoom.set_attribute(
                "style",
                "position: absolute; left: 100px; top: 50px; width: 300px; height: 200px; \
                 transform: scale(2); transform-origin: 0 0",
            );
            let target = scope.create_element("div");
            target.set_attribute(
                "style",
                "position: absolute; left: 40px; top: 40px; width: 100px; height: 40px",
            );
            target.set_attribute("tabindex", "0");
            let seen = seen_in.clone();
            let rid = events::register_handler(Rc::new(move || {
                seen.set(Some(events::get_click_context()));
            }));
            target.set_attribute("data-rid", &rid.0.to_string());
            zoom.append_child(&target);
            root.append_child(&zoom);
            root
        });
        app.mount_component(800.0, 600.0);
        app.resolve_and_repaint(800.0, 600.0);

        // A press at the painted centre.
        mouse(&mut app, down(280.0, 170.0, MouseButton::Left));
        let by_mouse = seen.take().expect("the press hit the painted box");
        assert_eq!(
            element_box(by_mouse),
            (180.0, 130.0, 200.0, 80.0),
            "the pointer path reports the painted box (PR1)"
        );

        // Tab onto it, then Enter.
        key(&mut app, KeyCode::Tab);
        assert!(
            matches!(app.focus_target, FocusTarget::Node(_)),
            "the tabindex element took focus, got {:?}",
            app.focus_target
        );
        key(&mut app, KeyCode::Enter);
        let by_key = seen.take().expect("Enter dispatched the same handler");

        assert_eq!(
            element_box(by_key),
            element_box(by_mouse),
            "keyboard activation and a click must describe the same element"
        );
        // The box the old walk synthesised: the untransformed layout rect.
        assert_ne!(
            element_box(by_key),
            (140.0, 90.0, 100.0, 40.0),
            "the untransformed layout box must not be reported"
        );
        // And the synthesised cursor is the painted centre, so placement logic
        // reading `mouse_x` lands on screen.
        assert_eq!((by_key.mouse_x, by_key.mouse_y), (280.0, 170.0));
    }

    /// A right-click is one of the three literal copies of the walk PR1 fixed.
    #[test]
    fn a_context_menu_reports_the_painted_box() {
        let seen: Seen = Rc::new(Cell::new(None));
        let seen_in = seen.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute("style", "position: relative; width: 800px; height: 600px");
            let panel = scope.create_element("div");
            panel.set_attribute(
                "style",
                "position: absolute; left: 100px; top: 60px; width: 300px; height: 200px; \
                 transform: translate(50px, 30px)",
            );
            let target = scope.create_element("div");
            target.set_attribute(
                "style",
                "position: absolute; left: 20px; top: 10px; width: 120px; height: 40px",
            );
            let seen = seen_in.clone();
            let rid = events::register_handler(Rc::new(move || {
                seen.set(Some(events::get_click_context()));
            }));
            target.set_attribute("data-oncontextmenu", &rid.0.to_string());
            panel.append_child(&target);
            root.append_child(&panel);
            root
        });
        app.mount_component(800.0, 600.0);
        app.resolve_and_repaint(800.0, 600.0);

        // Layout box (120,70)-(240,110); the panel's translate paints it at
        // (170,100)-(290,140).
        mouse(&mut app, down(200.0, 120.0, MouseButton::Right));
        let ctx = seen.take().expect("the right-click hit the painted box");
        assert_eq!(element_box(ctx), (170.0, 100.0, 120.0, 40.0));
        assert_ne!(
            (ctx.element_x, ctx.element_y),
            (120.0, 70.0),
            "the untransformed layout origin must not be reported"
        );
    }

    /// `data-onmousedown` is the third copy of the walk PR1 fixed.
    #[test]
    fn a_mouse_attr_reports_the_painted_box() {
        let seen: Seen = Rc::new(Cell::new(None));
        let seen_in = seen.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute("style", "position: relative; width: 800px; height: 600px");
            let panel = scope.create_element("div");
            panel.set_attribute(
                "style",
                "position: absolute; left: 100px; top: 60px; width: 300px; height: 200px; \
                 transform: translate(50px, 30px)",
            );
            let target = scope.create_element("div");
            target.set_attribute(
                "style",
                "position: absolute; left: 20px; top: 10px; width: 120px; height: 40px",
            );
            let seen = seen_in.clone();
            let rid = events::register_handler(Rc::new(move || {
                seen.set(Some(events::get_click_context()));
            }));
            target.set_attribute("data-onmousedown", &rid.0.to_string());
            panel.append_child(&target);
            root.append_child(&panel);
            root
        });
        app.mount_component(800.0, 600.0);
        app.resolve_and_repaint(800.0, 600.0);

        mouse(&mut app, down(200.0, 120.0, MouseButton::Left));
        let ctx = seen.take().expect("the press hit the painted box");
        assert_eq!(element_box(ctx), (170.0, 100.0, 120.0, 40.0));
        assert_ne!(
            (ctx.element_x, ctx.element_y),
            (120.0, 70.0),
            "the untransformed layout origin must not be reported"
        );
    }

    /// `data-ondragover` — the second copy. It fires on every motion event over
    /// a drop target, and a drop indicator drawn from `relative_x()` was drawn
    /// against the untransformed box.
    #[test]
    fn a_drag_over_target_reports_its_painted_box() {
        let seen: Seen = Rc::new(Cell::new(None));
        let seen_in = seen.clone();
        let ids: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
        let ids_in = ids.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute("style", "position: relative; width: 800px; height: 600px");
            let panel = scope.create_element("div");
            panel.set_attribute(
                "style",
                "position: absolute; left: 100px; top: 60px; width: 300px; height: 200px; \
                 transform: translate(50px, 30px)",
            );
            let target = scope.create_element("div");
            target.set_attribute(
                "style",
                "position: absolute; left: 20px; top: 10px; width: 120px; height: 40px",
            );
            let seen = seen_in.clone();
            let rid = events::register_handler(Rc::new(move || {
                seen.set(Some(events::get_click_context()));
            }));
            target.set_attribute("data-ondragover", &rid.0.to_string());
            panel.append_child(&target);
            root.append_child(&panel);
            ids_in.set(Some(target.node_id().0));
            root
        });
        app.mount_component(800.0, 600.0);
        app.resolve_and_repaint(800.0, 600.0);
        let target_id = ids.get().expect("the target id");

        RinchApp::dispatch_drag_attr_with_context(
            app.doc.as_ref().unwrap(),
            target_id,
            "data-ondragover",
            200.0,
            120.0,
        );
        let ctx = seen.take().expect("the drag-over handler ran");
        assert_eq!(element_box(ctx), (170.0, 100.0, 120.0, 40.0));
        assert_ne!(
            (ctx.element_x, ctx.element_y),
            (120.0, 70.0),
            "the untransformed layout origin must not be reported"
        );
    }

    /// The ancestor chain a handler converts coordinates through
    /// (`find_click_ancestor`). It has to describe the same boxes
    /// `ClickContext::element_x` does, or subtracting an ancestor's origin from
    /// `mouse_x` is arithmetic across two different spaces.
    #[test]
    fn the_click_ancestor_chain_reports_painted_boxes() {
        let panel_origin: Rc<Cell<Option<(f32, f32)>>> = Rc::new(Cell::new(None));
        let origin_in = panel_origin.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute("style", "position: relative; width: 800px; height: 600px");
            let panel = scope.create_element("div");
            panel.set_attribute(
                "style",
                "position: absolute; left: 100px; top: 60px; width: 300px; height: 200px; \
                 transform: translate(50px, 30px)",
            );
            panel.set_attribute("id", "panel");
            let target = scope.create_element("div");
            target.set_attribute(
                "style",
                "position: absolute; left: 20px; top: 10px; width: 120px; height: 40px",
            );
            let origin = origin_in.clone();
            let rid = events::register_handler(Rc::new(move || {
                origin.set(events::find_click_ancestor(|a| a.id == "panel").map(|a| (a.x, a.y)));
            }));
            target.set_attribute("data-rid", &rid.0.to_string());
            panel.append_child(&target);
            root.append_child(&panel);
            root
        });
        app.mount_component(800.0, 600.0);
        app.resolve_and_repaint(800.0, 600.0);

        mouse(&mut app, down(200.0, 120.0, MouseButton::Left));
        let origin = panel_origin.take().expect("the panel is in the chain");
        // The panel's layout origin is (100,60); its translate paints it at
        // (150,90), which is the origin the click's own `element_x` is measured
        // against.
        assert_eq!(origin, (150.0, 90.0));
        assert_ne!(
            origin,
            (100.0, 60.0),
            "the accumulating chain's untransformed origin must not be reported"
        );
    }

    /// `NodeHandle::bounds_signal`'s own documentation promises "the same frame
    /// `ClickContext::element_x` uses". PR1 moved `element_x` to the painted box
    /// and had to weaken that sentence; this is the test that lets it stand.
    #[test]
    fn bounds_signal_reports_the_painted_rect() {
        use rinch_core::reactive::{ElementBounds, Signal};

        let captured: Rc<Cell<Option<Signal<ElementBounds>>>> = Rc::new(Cell::new(None));
        let captured_in = captured.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute("style", "position: relative; width: 800px; height: 600px");
            let zoom = scope.create_element("div");
            zoom.set_attribute(
                "style",
                "position: absolute; left: 100px; top: 50px; width: 300px; height: 200px; \
                 transform: scale(2); transform-origin: 0 0",
            );
            let strip = scope.create_element("div");
            strip.set_attribute(
                "style",
                "position: absolute; left: 20px; top: 30px; width: 100px; height: 10px",
            );
            zoom.append_child(&strip);
            root.append_child(&zoom);
            captured_in.set(Some(strip.bounds_signal()));
            root
        });
        app.mount_component(800.0, 600.0);
        let bounds = captured.get().expect("bounds signal captured at mount");
        app.resize_layout(800, 600);

        // Layout box (120,80)-(220,90); doubled about (100,50) →
        // (140,110)-(340,130).
        let b = bounds.get();
        assert_eq!(
            (b.x, b.y, b.width, b.height),
            (140.0, 110.0, 200.0, 20.0),
            "got {b:?}"
        );
        assert_ne!(
            (b.x, b.y),
            (120.0, 80.0),
            "the untransformed layout origin is not the painted rect"
        );
        assert_ne!(
            b.width, 100.0,
            "a scaled element is painted at twice its layout width"
        );
    }

    /// An inline element's bounds signal is the union of its line fragments,
    /// the rect `NodeHandle::bounding_rect` and the browser answer (#2257):
    /// it was `(x, y, 0, 0)`, from the span's `0x0` layout ghost.
    #[test]
    fn an_inline_elements_bounds_signal_is_its_bounding_rect() {
        use rinch_core::reactive::{ElementBounds, Signal};

        let captured: Rc<Cell<Option<Signal<ElementBounds>>>> = Rc::new(Cell::new(None));
        let handle: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
        let (captured_in, handle_in) = (captured.clone(), handle.clone());
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute(
                "style",
                "width: 120px; padding: 10px 30px; font: 16px/20px sans-serif",
            );
            let before = scope.create_text("aaaa aaaa ");
            let span = scope.create_element("span");
            span.append_child(&scope.create_text("bbbb cccc dddd"));
            root.append_child(&before);
            root.append_child(&span);
            captured_in.set(Some(span.bounds_signal()));
            *handle_in.borrow_mut() = Some(span);
            root
        });
        app.mount_component(800.0, 600.0);
        let bounds = captured.get().expect("bounds signal captured at mount");
        app.resize_layout(800, 600);

        let b = bounds.get();
        let r = handle
            .borrow()
            .as_ref()
            .and_then(NodeHandle::bounding_rect)
            .expect("a laid-out span has a rect");
        assert!(b.width > 0.0 && b.height > 20.0, "two fragments: {b:?}");
        assert_eq!(
            (b.x, b.y, b.width, b.height),
            (r.x, r.y, r.width, r.height),
            "the bounds signal is the bounding rect"
        );
    }

    /// The latent non-transform bug in the same walk: `refresh_bounds_signals`
    /// had no `position: fixed` exception, so a fixed overlay's reported rect
    /// drifted upward as the page behind it scrolled — wrong today with no
    /// transform anywhere.
    #[test]
    fn a_fixed_node_reports_viewport_bounds_after_its_container_scrolls() {
        use rinch_core::reactive::{ElementBounds, Signal};

        let captured: Rc<Cell<Option<Signal<ElementBounds>>>> = Rc::new(Cell::new(None));
        let captured_in = captured.clone();
        let ids: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
        let ids_in = ids.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute("style", "position: relative; width: 800px; height: 600px");
            let page = scope.create_element("div");
            page.set_attribute(
                "style",
                "position: absolute; left: 0; top: 0; width: 400px; height: 300px; \
                 overflow: auto",
            );
            let tall = scope.create_element("div");
            tall.set_attribute("style", "width: 100%; height: 2000px");
            let overlay = scope.create_element("div");
            overlay.set_attribute(
                "style",
                "position: fixed; left: 40px; top: 60px; width: 120px; height: 50px; z-index: 5",
            );
            page.append_child(&tall);
            page.append_child(&overlay);
            root.append_child(&page);
            ids_in.set(Some(page.node_id().0));
            captured_in.set(Some(overlay.bounds_signal()));
            root
        });
        app.mount_component(800.0, 600.0);
        let bounds = captured.get().expect("bounds signal captured at mount");
        let page_id = ids.get().expect("the page id");
        app.resize_layout(800, 600);

        let before = bounds.get();
        assert_eq!((before.x, before.y), (40.0, 60.0), "got {before:?}");

        // Scroll the page 150px. A fixed box does not move.
        app.handle_event(
            PlatformEvent::MouseWheel {
                x: 200.0,
                y: 200.0,
                delta_x: 0.0,
                delta_y: -150.0,
            },
            (800, 600),
            1.0,
        );
        app.resize_layout(800, 600);
        assert_eq!(
            app.doc.as_ref().unwrap().borrow().tree.nodes[page_id]
                .scroll_offset
                .1,
            150.0,
            "the fixture must actually scroll for this to prove anything"
        );

        let after = bounds.get();
        assert_eq!(
            (after.x, after.y),
            (40.0, 60.0),
            "a fixed box's bounds are its viewport box, whatever the page does"
        );
        assert_ne!(
            after.y, -90.0,
            "the un-excepted walk subtracted the page's scroll"
        );
    }

    /// The inverse direction, where subtracting a painted origin is provably not
    /// enough: inside `scale(2)` a pointer 120 painted pixels into a field is 60
    /// field pixels in, so an AABB-offset answer picks a different character.
    /// Asserted through the caret, which is what the user sees, and against an
    /// untransformed copy of the same field rather than against a helper — the
    /// reference is "the field behaves the same either way in".
    #[test]
    fn a_click_in_a_scaled_field_places_the_caret_by_the_scaled_distance() {
        /// Mount one field, optionally inside a `scale(2)` wrapper, click at
        /// `click_x`, and report where the caret landed.
        fn caret_after_click(zoomed: bool, click_x: f32) -> usize {
            let oninput_id = register_input_handler(InputCallback::new(|_| {}));
            let mut app = RinchApp::new(move |scope: &mut RenderScope| {
                let root = scope.create_element("div");
                root.set_attribute("style", "position: relative; width: 800px; height: 600px");
                let wrapper = scope.create_element("div");
                wrapper.set_attribute(
                    "style",
                    if zoomed {
                        "position: absolute; left: 0; top: 0; width: 400px; height: 200px; \
                         transform: scale(2); transform-origin: 0 0"
                    } else {
                        "position: absolute; left: 0; top: 0; width: 400px; height: 200px"
                    },
                );
                let field = scope.create_element("input");
                field.set_attribute(
                    "style",
                    "position: absolute; left: 0; top: 0; width: 300px; height: 30px; \
                     padding: 0; border: 0; font-size: 16px",
                );
                field.set_attribute("value", "wwwwwwwwwwwwwwwwwwww");
                field.set_attribute("data-oninput", &oninput_id.0.to_string());
                wrapper.append_child(&field);
                root.append_child(&wrapper);
                root
            });
            app.mount_component(800.0, 600.0);
            app.resolve_and_repaint(800.0, 600.0);
            let y = if zoomed { 30.0 } else { 15.0 };
            app.handle_event(down(click_x, y, MouseButton::Left), (800, 600), 1.0);
            app.handle_event(
                PlatformEvent::MouseUp {
                    x: click_x,
                    y,
                    button: MouseButton::Left,
                },
                (800, 600),
                1.0,
            );
            app.focused_input_state
                .as_ref()
                .expect("the click focused the field")
                .selection
                .head
                .0
        }

        let reference = caret_after_click(false, 60.0);
        // The fixture has to put the caret well inside the run, or the two
        // candidate answers could coincide by accident.
        assert!(
            reference > 1,
            "the reference click must land mid-text, got {reference}"
        );

        assert_eq!(
            caret_after_click(true, 120.0),
            reference,
            "a click 120 painted px into a scale(2) field is 60 field px in"
        );
        // Subtracting the painted origin alone would have treated the pointer's
        // 120px as 120 field pixels — a different character.
        assert_ne!(
            caret_after_click(false, 120.0),
            reference,
            "the AABB-offset answer is a different character, so this test bites"
        );
    }

    /// The scrollbar drag delta lives in the container's own space, where the
    /// track length is: 40 painted pixels of pointer travel inside `scale(2)` is
    /// 20 pixels of track, so the thumb stays under the finger.
    #[test]
    fn a_scrollbar_drag_inside_a_scaled_container_tracks_the_thumb() {
        let scroll_of = |app: &RinchApp, id: u64| -> f64 {
            app.doc.as_ref().unwrap().borrow().tree.nodes[id]
                .scroll_offset
                .1
        };
        let ids: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
        let ids_in = ids.clone();
        let build = move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute("style", "position: relative; width: 800px; height: 600px");
            let zoom = scope.create_element("div");
            zoom.set_attribute(
                "style",
                "position: absolute; left: 0; top: 0; width: 400px; height: 300px; \
                 transform: scale(2); transform-origin: 0 0",
            );
            let sc = scope.create_element("div");
            sc.set_attribute(
                "style",
                "position: absolute; left: 0; top: 0; width: 200px; height: 100px; \
                 overflow: auto",
            );
            let tall = scope.create_element("div");
            tall.set_attribute("style", "width: 100%; height: 1100px");
            sc.append_child(&tall);
            zoom.append_child(&sc);
            root.append_child(&zoom);
            ids_in.set(Some(sc.node_id().0));
            root
        };
        let mut app = RinchApp::new(build);
        app.mount_component(800.0, 600.0);
        app.resolve_and_repaint(800.0, 600.0);
        let sc_id = ids.get().expect("the scroller id");

        // Painted box (0,0)-(400,200); the vertical strip is x∈[368,400].
        // Grab at the very top of the track so the jump-to-click ratio is 0.
        mouse(&mut app, down(384.0, 4.0, MouseButton::Left));
        assert!(
            app.scrollbar_drag.is_some(),
            "the press must land on the painted strip"
        );
        assert_eq!(scroll_of(&app, sc_id), 0.0, "grabbed at the track's start");

        // Drag 40 painted pixels down: 20 container pixels. The thumb here is
        // 96 * 100/1100 = 8.7 long, so paint draws it at the 20px minimum and
        // it can travel 76 of the 96px track over 1000px of scroll — 20px of
        // pointer is 20 * 1000/76 ≈ 263.16 of scroll (#400; this used to read
        // `1100 * 20/96` ≈ 229.17, which moved the thumb only 17.4px).
        mouse(&mut app, PlatformEvent::MouseMove { x: 384.0, y: 44.0 });
        let moved = scroll_of(&app, sc_id);
        let expected = 20.0 * 1000.0 / 76.0;
        assert!(
            (moved - expected).abs() < 0.5,
            "expected ~{expected}, got {moved}"
        );
        // Treating the pointer move as 40 track pixels would have scrolled
        // twice as far, which is what this test is about.
        assert!(
            moved < 40.0 * 1000.0 / 76.0 - 1.0,
            "the delta must be measured in the container's own space"
        );
    }
}

#[cfg(test)]
mod scroll_into_view_tests {
    use super::*;
    use std::cell::Cell;

    // #203 PR2 follow-up. `apply_scroll_into_view` decides whether an element
    // is visible and how far to scroll to make it so. "Visible" is a statement
    // about where the element is *painted*, but the walk this replaced summed
    // `layout.y` up the parent chain — so any transform between the scroll
    // container and the target sent the scroll somewhere the element is not.
    // It is the path Tab focus navigation uses, so the symptom is Tab landing
    // on a control and scrolling it off screen.
    //
    // Expected scroll offsets below are hand-computed from the CSS, and each
    // test states the value the layout-space walk produced so a regression to
    // it fails rather than passing on an overlap.

    /// Mount `container_children` inside a 400x200 `overflow-y: auto` container
    /// (itself inside `outer_style`), request scroll-into-view on the node the
    /// builder marks, and report the container's resulting scroll offset.
    ///
    /// `children` is a list of `(style, nested_style_or_empty)`: a non-empty
    /// second entry wraps the child around one `50px` target, and the target is
    /// what gets scrolled into view. Exactly one entry may be a wrapper.
    fn scroll_after_request(
        outer_style: &'static str,
        children: &[(&'static str, &'static str)],
    ) -> f64 {
        let ids: Rc<Cell<Option<(u64, u64)>>> = Rc::new(Cell::new(None));
        let ids_in = ids.clone();
        let children: Vec<(&'static str, &'static str)> = children.to_vec();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute("style", "position: relative; width: 800px; height: 600px");
            let outer = scope.create_element("div");
            outer.set_attribute("style", outer_style);
            let container = scope.create_element("div");
            container.set_attribute(
                "style",
                "position: absolute; left: 0; top: 0; width: 400px; height: 200px; \
                 overflow-y: auto",
            );
            let mut target_id = None;
            for (style, nested) in &children {
                let child = scope.create_element("div");
                child.set_attribute("style", style);
                if !nested.is_empty() {
                    let target = scope.create_element("div");
                    target.set_attribute("style", nested);
                    child.append_child(&target);
                    target_id = Some(target.node_id().0);
                }
                container.append_child(&child);
            }
            outer.append_child(&container);
            root.append_child(&outer);
            ids_in.set(Some((
                container.node_id().0,
                target_id.expect("one child must carry the target"),
            )));
            root
        });
        app.mount_component(800.0, 600.0);
        app.resolve_and_repaint(800.0, 600.0);
        let (container_id, target_id) = ids.get().expect("ids captured at mount");

        {
            let doc = app.doc.as_ref().expect("mounted");
            let mut d = doc.borrow_mut();
            d.request_scroll_into_view(rinch_core::dom::NodeId(target_id));
            // The real caller (`set_focus_target`) dirties the DOM on the same
            // pass; `resolve_and_repaint` short-circuits on a clean tree and
            // would never reach `apply_scroll_into_view`.
            d.tree.invalidation.dirty_nodes.insert(target_id);
        }
        app.resolve_and_repaint(800.0, 600.0);

        app.doc.as_ref().unwrap().borrow().tree.nodes[container_id]
            .scroll_offset
            .1
    }

    /// A target its wrapper translates *up* into the visible band. Layout puts
    /// it below the fold; paint does not. Nothing should move.
    #[test]
    fn a_translated_subtree_already_in_view_is_not_scrolled() {
        // spacer 0..500, wrapper 500..600 (translated -400 → paints 100..200),
        // target 500..550 by layout, painted 100..150 — inside [0, 200].
        let scroll = scroll_after_request(
            "position: relative",
            &[
                ("height: 500px", ""),
                (
                    "transform: translateY(-400px); height: 100px",
                    "height: 50px",
                ),
            ],
        );
        assert_eq!(scroll, 0.0, "the painted target is already visible");
        // The layout-space walk read `rel_y = 500`, called it below the fold
        // and scrolled to 550 - 200 = 350 — pushing a visible element away.
        assert_ne!(scroll, 350.0, "the layout box is not what visibility means");
    }

    /// The same fault in the other direction: layout says visible, paint says
    /// far below. This is the one that strands a Tab target off screen.
    #[test]
    fn a_translated_subtree_below_the_fold_is_scrolled_to() {
        // wrapper 0..100 translated +400 → target painted 400..450; the
        // container shows [0, 200], so it must scroll 450 - 200 = 250.
        let scroll = scroll_after_request(
            "position: relative",
            &[
                (
                    "transform: translateY(400px); height: 100px",
                    "height: 50px",
                ),
                ("height: 800px", ""),
            ],
        );
        assert_eq!(scroll, 250.0);
        assert_ne!(
            scroll, 0.0,
            "the layout-space walk thought a target painted 400px down was visible"
        );
    }

    /// The scale case, and the reason there is no division anywhere in the fix.
    /// `paint_node` composes the zoom's transform about the zoom's *own*
    /// origin, which the scroll moves too — so the painted box tracks the
    /// scroll 1:1 however deep the scale. Halving the distance "to undo the
    /// scale" would leave the element still cut off.
    #[test]
    fn a_scaled_subtree_scrolls_by_the_painted_distance() {
        // The zoom box sits at the container's origin under scale(2) about its
        // own top-left. Its 150px of top padding puts the target's layout box
        // at 150..200, so the target paints at 300..400. The container shows
        // [0, 200] → scroll 400 - 200 = 200, not 100.
        // (Padding, not a margin on the target: a margin collapses through the
        // wrapper and moves the wrapper instead, which is a different fixture.)
        let scroll = scroll_after_request(
            "position: relative",
            &[
                (
                    "transform: scale(2); transform-origin: 0 0; \
                     height: 400px; padding-top: 150px",
                    "height: 50px",
                ),
                ("height: 800px", ""),
            ],
        );
        assert_eq!(scroll, 200.0, "the painted distance, not half of it");
        assert_ne!(
            scroll, 100.0,
            "dividing by the composed scale leaves the target below the fold"
        );
        assert_ne!(
            scroll, 0.0,
            "the layout-space walk saw a 150..200 box and called it visible"
        );
    }

    /// The container's *own* transform must be **inverted out**, not merely
    /// subtracted: `scroll_offset` moves content in the container's own space,
    /// so the measurement has to be taken there.
    ///
    /// A scale on the container is what separates the two. Under `scale(2)` a
    /// target 350 container-pixels down paints 700 viewport-pixels below the
    /// container's painted origin, so subtracting that origin — which is exact
    /// for a translate, and is why this test scales rather than translates —
    /// would scroll roughly twice as far as the content can justify.
    #[test]
    fn the_containers_own_scale_does_not_change_the_scroll() {
        // Content: 300 + 50 + 1650 = 2000, so max_scroll is 1800 and neither
        // candidate answer is clamped. Target at container-local 300..350;
        // the container shows [0, 200] → scroll 350 - 200 = 150.
        let children: &[(&'static str, &'static str)] = &[
            ("height: 300px", ""),
            ("height: 50px", "height: 50px"),
            ("height: 1650px", ""),
        ];
        let plain = scroll_after_request("position: relative", children);
        let scaled = scroll_after_request(
            "position: relative; transform: scale(2); transform-origin: 0 0",
            children,
        );

        assert_eq!(plain, 150.0);
        assert_eq!(
            scaled, plain,
            "a transform on the container itself moves the container, not its content"
        );
        // Measuring in viewport space would have read the target's painted
        // bottom as 700 below the container's painted origin and scrolled 500.
        assert_ne!(scaled, 500.0, "the container's own scale must divide out");
    }

    // ── the editor caret ────────────────────────────────────────────────────

    /// The caret moving below the fold of a scroll container scrolls it into view
    /// — the editor's half of this machinery, end to end over a real editor in a
    /// real `overflow-y: auto` scroller.
    ///
    /// `RinchDomEditorView::update_caret` has always returned
    /// `ViewRequest::ScrollSelectionIntoView`, and `EditorHandle::update_caret`
    /// used to throw the vector away, so the request had no consumer anywhere in
    /// the tree and typing past the bottom of a scroller left the caret off
    /// screen. The handle now fulfils it as a `scroll_into_view()` on the caret
    /// element, and the runtime applies it *in the same frame* as the caret pass
    /// that raised it (the drain at the top of `resolve_and_repaint` runs before
    /// that pass, so a request made there would otherwise wait for an unrelated
    /// relayout).
    ///
    /// The second half of the test is the gate: the caret pass runs on **every**
    /// frame, so an ungated request would re-scroll for ever and a user who
    /// wheel-scrolled away from their caret would be dragged back to it.
    #[cfg(feature = "windowing")]
    #[test]
    fn a_caret_move_below_the_fold_scrolls_the_editor_into_view() {
        use rinch_editor_core::{Pos, Selection};

        let ids: Rc<Cell<Option<(u64, u64)>>> = Rc::new(Cell::new(None));
        let ids_in = ids.clone();
        let handle = crate::editor::create_editor();
        // 40 paragraphs: far taller than the 120px scroller, so a cursor in the
        // last one is well below the fold.
        let html: String = (0..40).map(|i| format!("<p>line {i}</p>")).collect();
        assert!(handle.load_html(&html));
        let handle_in = handle.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute("style", "width: 800px; height: 600px");
            let scroller = scope.create_element("div");
            scroller.set_attribute("style", "width: 400px; height: 120px; overflow-y: auto");
            let editor = handle_in.mount(scope);
            scroller.append_child(&editor);
            root.append_child(&scroller);
            ids_in.set(Some((scroller.node_id().0, editor.node_id().0)));
            root
        });
        app.mount_component(800.0, 600.0);
        app.resolve_and_repaint(800.0, 600.0);
        let (scroller_id, editor_id) = ids.get().expect("ids captured at mount");

        // The caret pass only renders the *focused* editor's overlays.
        app.focus_target = FocusTarget::Editor(editor_id);

        let scroll_of = |app: &RinchApp| {
            app.doc.as_ref().unwrap().borrow().tree.nodes[scroller_id]
                .scroll_offset
                .1
        };
        // One frame of the real input path: the handler refreshes the overlays
        // (which moves the caret and raises the request), and the repaint it
        // schedules resolves layout and applies the scroll.
        let frame = |app: &mut RinchApp| {
            app.refresh_editor_overlays();
            app.resolve_and_repaint(800.0, 600.0);
        };

        // A cursor at the very top of the document: already visible, no scroll.
        handle.set_selection(Selection::cursor(Pos(1)));
        frame(&mut app);
        assert_eq!(
            scroll_of(&app),
            0.0,
            "a caret already in view must not move the scroller"
        );

        // Now put the cursor in the last paragraph. doc(p*40) with "line N" in
        // each: the final paragraph's content starts well past the fold.
        let doc = handle.doc();
        handle.set_selection(Selection::cursor(Pos(doc.content_size() - 1)));
        frame(&mut app);

        let scrolled = scroll_of(&app);
        assert!(
            scrolled > 0.0,
            "a caret below the fold scrolls the container (got {scrolled})"
        );
        assert!(caret_is_visible(&app, scroller_id), "and lands it in view");

        // Every subsequent frame re-runs the caret pass with the same selection.
        // Nothing may move again — this is the gate that keeps a wheel-scroll
        // from being undone on the next frame.
        for _ in 0..3 {
            frame(&mut app);
        }
        assert_eq!(
            scroll_of(&app),
            scrolled,
            "a repeat caret pass on an unchanged selection scrolls no further"
        );

        // And the user scrolling away stays scrolled away.
        {
            let doc = app.doc.as_ref().unwrap();
            let mut d = doc.borrow_mut();
            d.tree.nodes[scroller_id].scroll_offset.1 = 0.0;
            d.tree.invalidation.dirty_nodes.insert(scroller_id);
        }
        frame(&mut app);
        assert_eq!(
            scroll_of(&app),
            0.0,
            "the caret pass must not drag a user who scrolled away back to the caret"
        );
    }

    /// The other native path, and why `apply_scroll_into_view` had to be called a
    /// second time inside `resolve_and_repaint`.
    ///
    /// When the caret moves because the *document* changed — typing, a remote
    /// collaboration delta, a programmatic edit — nothing calls
    /// `refresh_editor_overlays`; the caret moves in `resolve_and_repaint`'s own
    /// post-layout pass. That pass runs *after* the frame's one drain, and it then
    /// consumes the dirty set it produced, so the next frame short-circuits on a
    /// clean tree and the request sits in the queue until some unrelated relayout
    /// comes along. Applying it in-frame, against the re-resolve the pass already
    /// does, is what makes typing past the bottom of a scroller work.
    #[cfg(feature = "windowing")]
    #[test]
    fn typing_below_the_fold_scrolls_within_the_same_frame() {
        use rinch_editor_core::{Pos, Selection};

        let ids: Rc<Cell<Option<(u64, u64)>>> = Rc::new(Cell::new(None));
        let ids_in = ids.clone();
        let handle = crate::editor::create_editor();
        let html: String = (0..40).map(|i| format!("<p>line {i}</p>")).collect();
        assert!(handle.load_html(&html));
        let handle_in = handle.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            root.set_attribute("style", "width: 800px; height: 600px");
            let scroller = scope.create_element("div");
            scroller.set_attribute("style", "width: 400px; height: 120px; overflow-y: auto");
            let editor = handle_in.mount(scope);
            scroller.append_child(&editor);
            root.append_child(&scroller);
            ids_in.set(Some((scroller.node_id().0, editor.node_id().0)));
            root
        });
        app.mount_component(800.0, 600.0);
        app.resolve_and_repaint(800.0, 600.0);
        let (scroller_id, editor_id) = ids.get().expect("ids captured at mount");
        app.focus_target = FocusTarget::Editor(editor_id);

        let scroll_of = |app: &RinchApp| {
            app.doc.as_ref().unwrap().borrow().tree.nodes[scroller_id]
                .scroll_offset
                .1
        };
        assert_eq!(scroll_of(&app), 0.0);

        // Type at the very end of the document. The edit patches the host, so this
        // frame does not short-circuit — and the caret it moves is raised inside
        // the frame's own caret pass, not by an input handler beforehand.
        let doc = handle.doc();
        handle.set_selection(Selection::cursor(Pos(doc.content_size() - 1)));
        assert!(handle.insert_text("!"));
        app.resolve_and_repaint(800.0, 600.0);

        let scrolled = scroll_of(&app);
        assert!(
            scrolled > 0.0,
            "the scroll must land in the frame that moved the caret (got {scrolled})"
        );
        assert!(caret_is_visible(&app, scroller_id));
    }

    /// Whether the focused editor's caret overlay paints inside `scroller`'s
    /// visible band — the same question `apply_scroll_into_view` asks, read back.
    #[cfg(feature = "windowing")]
    fn caret_is_visible(app: &RinchApp, scroller_id: u64) -> bool {
        let doc = app.doc.as_ref().unwrap();
        let d = doc.borrow();
        let caret = d
            .tree
            .nodes
            .iter()
            .map(|(id, _)| id)
            .find(|&id| {
                d.tree
                    .nodes
                    .get(id)
                    .is_some_and(|n| n.attributes().contains_key("data-pm-caret"))
            })
            .expect("a caret overlay exists");
        let painted = rinch_dom::paint::painted_border_box(&d.tree, caret, 1.0);
        let local = |y: f64| {
            rinch_dom::paint::point_in_painted_box(&d.tree, scroller_id, 1.0, painted.x0, y)
                .map(|(_, ly)| ly)
        };
        let (Some(top), Some(bottom)) = (local(painted.y0), local(painted.y1)) else {
            return false;
        };
        let visible_height = d.client_height(rinch_core::dom::NodeId(scroller_id));
        top >= -0.5 && bottom <= visible_height + 0.5
    }
}

/// The ordinary click path's half of what `oncontextmenu_viewport_tests` pins
/// for right-click.
///
/// That module drives a right-click and checks the `ClickContext` it leaves
/// agrees with `layout_viewport`; these drive an ordinary left-click at a
/// scale a phone actually uses, the degenerate 1x case where surface and
/// viewport coincide, and the re-layout `handle_event` runs off the same
/// parameter. The last one is not a `ClickContext` question at all — it is the
/// desktop fault of #246 reached through the event path rather than the paint
/// preamble — and nothing upstream covers it.
#[cfg(test)]
mod click_viewport_tests {
    use super::*;
    use std::cell::Cell;

    /// A moto g stylus 5G: a 1080x2460 surface at density 400 (2.5x), which is
    /// a 432x984 CSS-pixel viewport. Dividing that surface twice — once in the
    /// shell, once here — gives 173x394.
    const PHYSICAL: (u32, u32) = (1080, 2460);
    const SCALE: f64 = 2.5;

    /// Mount a clickable 200x48 box at `viewport`, click its middle with
    /// `handle_event` told `window_size`/`scale`, and report the viewport the
    /// handler's `ClickContext` carried.
    fn viewport_seen_by_a_click(
        viewport: (f32, f32),
        window_size: (u32, u32),
        scale: f64,
    ) -> Option<(f32, f32)> {
        let seen: Rc<Cell<Option<(f32, f32)>>> = Rc::new(Cell::new(None));
        let seen_in = seen.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            let target = scope.create_element("div");
            target.set_attribute("style", "width: 200px; height: 48px");
            let seen = seen_in.clone();
            let rid = scope.register_handler(move || {
                let ctx = rinch_core::events::get_click_context();
                seen.set(Some((ctx.viewport_width, ctx.viewport_height)));
            });
            target.set_attribute("data-rid", &rid.0.to_string());
            root.append_child(&target);
            root
        });
        app.mount_component(viewport.0, viewport.1);
        app.resolve_and_repaint(viewport.0, viewport.1);
        app.handle_event(
            PlatformEvent::MouseDown {
                x: 100.0,
                y: 24.0,
                button: MouseButton::Left,
            },
            window_size,
            scale,
        );
        seen.get()
    }

    /// `handle_event` is handed the *physical* surface size and derives the
    /// CSS-pixel viewport itself, so a shell that pre-divides leaves
    /// `ClickContext` reporting `physical / scale²`. Hit-testing never notices —
    /// pointer coordinates are converted separately and the document is laid out
    /// at the logical size either way — but anything that positions against the
    /// viewport does: a dropdown opened halfway down a 984px screen sees 394px
    /// of screen, decides there is no room below, and opens upward off the top
    /// of its scroll box.
    #[test]
    fn click_context_viewport_is_the_logical_size_not_the_surface() {
        assert_eq!(
            viewport_seen_by_a_click((432.0, 984.0), PHYSICAL, SCALE),
            Some((432.0, 984.0)),
            "a 1080x2460 surface at 2.5x is a 432x984 viewport, not the surface \
             itself and not the 173x394 that dividing it twice gives"
        );
    }

    /// The same parameter also drives every re-layout `handle_event` runs, and
    /// those read it as the CSS-pixel viewport. Handing the surface size
    /// straight to `resolve_and_repaint` lays the document out `scale_factor`
    /// times too wide — the desktop fault of #246, reached here through the
    /// event path rather than the paint preamble.
    #[test]
    fn a_re_layout_from_an_event_uses_the_logical_viewport() {
        let id: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
        let id_in = id.clone();
        let mut app = RinchApp::new(move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            let full = scope.create_element("div");
            full.set_attribute("style", "width: 100%; height: 40px");
            id_in.set(Some(full.node_id().0));
            root.append_child(&full);
            root
        });
        app.mount_component(432.0, 984.0);
        app.resolve_and_repaint(432.0, 984.0);
        let full_id = id.get().expect("node id captured at mount");

        // Dirty the tree so the re-layout actually runs (`resolve_and_repaint`
        // short-circuits on a clean document).
        {
            let doc = app.doc.as_ref().unwrap();
            doc.borrow_mut()
                .tree
                .invalidation
                .dirty_nodes
                .insert(full_id);
        }
        app.handle_event(
            PlatformEvent::UserEvent(UserEvent::ReRender),
            PHYSICAL,
            SCALE,
        );

        let width = {
            let d = app.doc.as_ref().unwrap().borrow();
            d.tree.get(full_id).unwrap().layout.width
        };
        assert_eq!(
            width, 432.0,
            "a width:100% box spans the 432px logical viewport, not the 1080px surface"
        );
    }

    /// The other direction: at 1x the surface *is* the viewport, so removing the
    /// division rather than fixing the call site would still be wrong.
    #[test]
    fn click_context_viewport_equals_the_surface_at_1x() {
        assert_eq!(
            viewport_seen_by_a_click((800.0, 600.0), (800, 600), 1.0),
            Some((800.0, 600.0)),
            "an unscaled surface is its own viewport"
        );
    }
}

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
mod pointer_lock_2092_tests;
#[cfg(test)]
mod review_1687_tests;
#[cfg(test)]
mod scroll_into_view_event_tests;
#[cfg(test)]
mod scroll_into_view_nested_842_tests;
#[cfg(test)]
mod scroll_into_view_review_2014_tests;
#[cfg(test)]
mod scrollbar_over_draggable_tests;
#[cfg(test)]
mod scrollbar_over_editor_tests;
#[cfg(test)]
mod scrollbar_over_stacking_child_tests;
#[cfg(test)]
mod surface_bind_element_2219_tests;
#[cfg(test)]
mod window_facts_1770_tests;

/// What [`RinchApp::collect_tab_stops_from`] found under a root.
struct TabStops {
    /// Every Tab stop, in tree order, with the `tabindex` it behaves as.
    stops: Vec<(u64, i32)>,
    /// How many of `stops` precede the probe in tree order, when the probe was
    /// inside the root.
    probe_rank: Option<usize>,
}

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
