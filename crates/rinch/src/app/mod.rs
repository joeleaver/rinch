//! Platform-agnostic application logic.
//!
//! `RinchApp` holds the reactive document, scene graph, cursor state, devtools,
//! and all input-handling logic that is independent of the windowing backend.
//! The desktop shell (winit + wgpu) translates native events into
//! [`PlatformEvent`]s, feeds them to `RinchApp`, and processes the returned
//! [`AppAction`]s.

mod click_handling;
mod click_target;
mod dblclick;
mod field_select;
mod input_text_geometry;
#[cfg(any(feature = "windowing", test))]
mod keyboard_inset;
mod label_activation;
mod scroll_into_view;
mod surface_press;

// The app's unit tests live under `tests/`, one module per behaviour, with
// the helpers they share (#3514). Tests of one module's internals that the
// module declares itself, through `#[path]` (`hit_testing`, `content_size`,
// `software_frame`), stay beside it.
#[cfg(test)]
pub(crate) mod tests;

mod color_scheme;
#[cfg(feature = "debug")]
mod debug_commands;
#[cfg(feature = "debug")]
mod debug_keyboard;
#[cfg(feature = "debug")]
mod debug_pointer;
#[cfg(feature = "debug")]
mod debug_text_geometry;
mod deferred_work;
mod devtools_keys;
#[cfg(software_shell)]
mod drag_ghost_software;
#[cfg(software_shell)]
pub(crate) mod pixels_log;
#[cfg(software_shell)]
mod software_frame;
mod spellcheck;
// Keys by W3C name, for the two callers that synthesize keystrokes: the
// debug interface and the public test harness (#2553).
#[cfg(any(feature = "debug", all(feature = "testing", feature = "windowing")))]
pub(crate) mod key_names;
mod text_keymap;
pub(crate) use text_keymap::{TextKeyAction, TextKeymap, TextMotion, text_key_action};
mod about_to_wait;
mod animation_clock;
#[cfg(gpu_frames)]
// Only the GPU window has a fallback that asks.
#[cfg_attr(not(all(feature = "gpu-renderer", software_shell)), allow(dead_code))]
mod base_reasons;
mod content_size;
mod dom_drag;
mod dom_file_drop;
mod drag_auto_scroll;
#[cfg(feature = "windowing")]
mod editor_composition_end;
#[cfg(feature = "windowing")]
mod editor_file_drop;
#[cfg(feature = "windowing")]
mod editor_hit;
#[cfg(feature = "windowing")]
mod editor_keys;
#[cfg(feature = "windowing")]
mod editor_paste;
#[cfg(feature = "windowing")]
mod editor_pointer;
mod editor_tab_stop;
#[cfg(feature = "windowing")]
mod editor_vertical_motion;
mod event_dispatch;
mod event_preamble;
mod focus;
#[cfg(any(feature = "windowing", feature = "embed", test))]
mod focus_ime;
mod focus_modality;
pub(crate) mod hit_testing;
mod hover;
mod ime_dispatch;
mod key_code;
mod key_events;
mod key_fallback;
mod key_naming;
mod keyboard_context_menu;
mod mouse_attr_dispatch;
mod outside_press;
mod pointer_move;
mod pointer_press;
mod pointer_release;
mod press_pointer;
mod press_targets;
pub(crate) mod released_buttons;
mod repeat_press;
mod scroll_by;
mod surface_capture;
// A window's input region (#2741): the desktop shell's alone.
#[cfg(feature = "windowing")]
pub(crate) mod input_region;
mod keyboard_scroll;
mod scroll_curve;
mod scroll_snap;
mod scroll_snap_fling;
mod select_keys;
mod select_widget;
mod selection_owner;
mod smooth_wheel;
#[cfg(gpu_frames)]
mod split_seen;
mod text_context_menu;
mod text_menu_input;
mod text_menu_panel;
mod text_menu_spelling;
mod text_menu_target;
mod text_selection;
mod text_selection_all;
mod text_selection_copy;
mod text_selection_keys;
mod text_selection_order;
mod text_selection_roots;
mod text_selection_runs;
mod text_selection_text;
mod text_selection_units;
mod title_tooltip;
// What an on-screen keyboard is told of the field: the iOS shell's alone.
#[cfg(all(feature = "windowing", any(target_os = "ios", test)))]
pub(crate) mod typing;
// Selecting with a finger, the iOS shell's alone too.
#[cfg(all(feature = "windowing", any(target_os = "ios", test)))]
pub(crate) mod touch_selection;
pub(crate) mod user_input;
mod wheel_dispatch;
mod window_focus_change;

pub use devtools_keys::{DEVTOOLS_DEFAULT, DEVTOOLS_ENV, set_devtools_default};
#[cfg(any(feature = "windowing", feature = "embed", test))]
pub use focus_ime::{ImeChange, ImeState};
pub use focus_modality::set_startup_focus_ring_default;
pub(crate) use hit_testing::*;
pub use smooth_wheel::set_smooth_wheel_scroll_default;
pub use text_context_menu::{
    TextContextMenuPresentation, TextEditAction, TextEditState, TextSpelling,
};
pub use title_tooltip::{TITLE_TOOLTIP_DELAY, set_title_tooltips_default};

#[cfg(feature = "a11y")]
mod a11y_actions;
mod construction;
mod document_lifecycle;
mod drag_state;
mod focus_queries;
mod focus_requests;
mod focus_target;
mod focusability;
mod fonts_and_theme;
mod frame_damage;
#[cfg(gpu_frames)]
mod gpu_frame;
mod hit_memo;
mod input_caret_motion;
mod input_commands;
mod input_editing;
mod input_focus;
mod inspect_overlay;
mod keyboard_activation;
mod layout_pass;
mod numeric_input;
#[cfg(gpu_frames)]
mod overlay_frame;
mod pending_work;
mod perf_frame;
mod range_drag;
pub(crate) mod raw_host;
mod render_surfaces;
mod rinch_app;
mod scene_build;
mod scroll_snap_events;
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
#[cfg(damage_frames)]
use frame_damage::FrameDamage;
pub(crate) use hit_memo::HitMemo;
pub(crate) use input_commands::word_around;
use input_focus::selection_for_range;
pub(crate) use input_focus::utf16_units_to_byte_offset;
#[cfg(all(test, software_shell))]
pub(crate) use perf_frame::RERENDER_EVENTS_QUEUED;
#[cfg(all(test, any(feature = "windowing", feature = "android")))]
pub(crate) use perf_frame::RERENDER_EVENTS_TEST_LOCK;
#[cfg(feature = "windowing")]
pub(crate) use perf_frame::count_doc_rerender;
use perf_frame::count_doc_rerenders;
pub(crate) use perf_frame::take_unattributed_perf;
pub use rinch_app::RinchApp;
#[cfg(gpu_frames)]
pub use scene_build::GpuFrame;
#[cfg(gpu_frames)]
pub(crate) use scene_build::GpuFrameKind;
#[cfg(gpu_frames)]
pub(crate) use scene_build::SPLIT_TAINT_FRAMES;
#[cfg(gpu_frames)]
use scene_build::{SPLIT_CAP_RETRY_FRAMES, SplitPaint};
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
