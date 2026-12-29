//! The pointer: drags, drops, touches, the wheel, context menus, render surfaces.
//!
//! Each module runs in a page of its own (`it/support/page_frame.rs`).

mod context_menu_chorded_move_3516;
mod context_menu_keyboard_3386;
mod context_menu_portal;
mod context_menu_press_kinds_3509;
mod context_menu_repeat_press_3488;
mod context_menu_suppression;
mod context_menu_viewport_1761;
mod dblclick_3341;
mod disabled_click_3772;
mod draggable_child_click_2133;
mod drop_point_1822;
mod element_wheel;
mod files_1771;
mod graph_canvas_wheel;
mod pointer_lock_2092;
mod raw_input_3893;
mod render_surface_key_fallthrough_482;
mod render_surface_pacing_1768;
mod render_surface_pointer_events;
mod render_surface_renewal_2813;
mod repeat_press_fixture;
mod scroll_lock;
mod sortable_2091;
mod sortable_2154;
mod sortable_async_focus_3071;
mod surface_bind_element_2219;
mod svg_click_ancestors;
mod touch_deferral_1582_1588;
mod touch_deferral_1609_review;
