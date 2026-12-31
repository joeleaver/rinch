//! Core types and traits for rinch.

// Android's target spec carries no `has-thread-local` (only `tls-model:
// emulated`), so `std::sys::thread_local` routes every `thread_local!` in
// this crate through its OS-key-based `os` backend instead of the host's
// `native` one. The `native` backend's `thread_local_inner!` macro has two
// arms — `const $init` builds a real eager `#[thread_local]` static, plain
// `$init` builds a lazy one — so whether a static is already `const {}` is
// structurally visible to clippy there. The `os` backend has only one arm:
// a `const {}` initializer and a plain one both end up in the identical
// `fn() -> T { .. }` thunk registered with an OS TLS key, so that
// distinction is erased before `missing_const_for_thread_local` ever runs.
// The lint then fires on every thread_local in this crate regardless of
// whether it is already const — and even suggests wrapping ones that
// cannot compile as const at all (e.g. a `HashMap::new()` initializer,
// whose `RandomState` is not const-evaluable; the suggested fix produces
// E0015 if actually applied on this target). It therefore carries zero
// signal on Android specifically, by construction — not merely noise —
// while remaining a real, correctly-firing lint on every other target
// (including this crate's own `wasm32-unknown-unknown` clippy gate), where
// it is left enabled. See #598.
#![cfg_attr(target_os = "android", allow(clippy::missing_const_for_thread_local))]

#[doc(hidden)]
pub mod attempt;
pub mod component_prop;
pub mod content_sizing;
pub mod context;
pub mod doc_keyed;
pub mod dom;
pub mod element;
pub mod event;
pub mod events;
pub mod file;
mod fn_slot;
pub mod font_defaults;
pub mod for_loop;
#[doc(hidden)]
pub mod for_loop_typing;
pub mod html_entities;
pub mod image;
#[doc(hidden)]
pub mod leftovers;
/// Capturing one thread's `tracing` events in tests (`test-util`; the crate's
/// own test targets turn it on through their self dev-dependency).
#[cfg(feature = "test-util")]
pub mod log_capture;
pub mod main_thread;
pub mod match_dom;
pub mod popup_placement;
pub mod reactive;
pub mod reconcile;
pub mod show;
pub mod task;
/// A private `dbus-daemon` for tests of D-Bus clients (`test-util`, Linux and
/// the BSDs). The one copy every crate's tests use; a missing daemon fails the
/// test rather than skipping it (#3393).
#[cfg(all(
    feature = "test-util",
    any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "dragonfly",
        target_os = "netbsd",
        target_os = "openbsd"
    )
))]
pub mod test_dbus;
/// The check every integration-test program runs on itself: every file under
/// its directory (`tests/it/`, or another through
/// `assert_every_file_is_a_module_in`) is reached by a `mod` line
/// (`test-util`). The one copy every crate's guard calls (#3196).
#[cfg(feature = "test-util")]
pub mod test_program;
pub mod timer;
pub mod video_sink;
pub mod virtual_list;
#[doc(hidden)]
pub mod worker_loop;

#[cfg(test)]
mod batch_dom_order_tests;
#[cfg(test)]
mod cache_scope_733_tests;
#[cfg(test)]
mod node_lifetime_tests;
/// The post-condition of `remove` vs `discard` across the reactive helpers
/// (issue #719). Needs `MockDomDocument`, which is `cfg(test)` here.
#[cfg(test)]
mod reinsertion_tests;

// Re-export image loading types
pub use component_prop::DefaultProp;
pub use doc_keyed::{DocKeyed, DocList, DocMap, ForgetDoc, Removed, doc_entries, forget_doc};
pub use image::{ImageLoadResult, ImageLoader};

// Re-export element types for convenience
pub use element::{
    BaseStyles, Callback, Children, Component, ComponentSheet, ComponentSheets, ComponentStyles,
    Element, ForItem, HandlerId, IntoDom, IntoElement, IntoEventHandler, MenuBarContext,
    MenuBarLayout, MenuBarRenderer, Reactive, ThemeCss, ThemeProviderProps, ValueCallback,
    WindowProps,
};

// Re-export Show and For functions (fine-grained DOM-based)
pub use for_loop::{
    FineForBuilder, KeySource, for_each_dom, for_each_dom_typed,
    for_each_dom_typed_with_key_source, for_each_dom_with_key_source, to_for_items,
};
#[doc(hidden)]
pub use for_loop_typing::{for_key_of, for_view_of};
pub use match_dom::{match_dom, match_dom_rebinding};
pub use show::{FineShowBuilder, show_dom, show_dom_rebinding};
pub use virtual_list::{ListItems, virtual_list};

// Re-export reconciliation types
pub use reconcile::{ListOp, diff_keyed};

// Re-export the main-thread callback-parking primitive
pub use main_thread::{
    MainCallbackId, cancel_main_callback, park_answer, park_main_callback, resume_main_callback,
};

// Futures on the UI thread (issue #1767)
pub use task::{Sleep, TaskHandle, sleep, spawn_local};

// Re-export cross-platform timers
pub use timer::{
    IntervalHandle, TimeoutHandle, clear_interval, clear_timeout, fire_timeout, set_interval,
    set_timeout, set_timer_backend, set_timer_backend_with_cancel, set_yield_backend, timers_fire,
    yield_now,
};

// Re-export reactive types for convenience
pub use reactive::{
    Effect, ElementBounds, HostThread, HostWaker, Memo, OwnedCounts, Owner, PollRate, Scope,
    Signal, SignalChangeSubscription, TrackingSuspended, add_host_waker, batch, claim_main_thread,
    clear_main_callbacks, clear_on_signal_change, clear_signals_changed, current_owner, derived,
    dispatch_main_callback, drain_main_callbacks, drain_polls, flush_pending_effects,
    is_main_thread, main_callbacks_pending, mark_host_thread, note_host_change, poll_signal,
    queue_main_callback, register_bounds_signal, register_main_thread, run_on_main_thread,
    set_cross_thread_dispatcher, set_cross_thread_dispatcher_if_unset, set_on_signal_change,
    signals_changed, subscribe_signal_change, suppress_effect_flush, suspend_tracking, unowned,
    untracked, untracked_handler, update_bounds_signals, update_direction_signals,
    update_scroll_size_signals, update_viewport_signals,
};

// Re-export context for sharing state across components
pub use context::{
    CallbackFrame, CallbackFrameGuard, ContextRootGuard, DispatchDocGuard, DisposingDocGuard,
    clear_context, clear_context_for_root, create_context, create_store, current_context_root,
    current_dispatching_doc, doc_identity, doc_matches, push_context_root, push_dispatching_doc,
    push_disposing_doc, try_use_context, try_use_store, use_context, use_store,
};

// Re-export event handling types
pub use events::{
    AncestorBounds, AppKeyListener, ClickContext, ConfigurationChangeHandler, DismissHandle, Drag,
    DragContext, EventCallback, EventHandlerId, FileDropCallback, FocusRequest, FocusStep,
    InputCallback, InputContext, KeyCallback, KeyEventData, KeyEventKind, ModifierState,
    MouseButton, PasteEventData, PasteInterceptor, PopupKeyAnswer, PopupKeyPress, PrimaryButton,
    ScrollEvent, SelectionAction, SnapEvent, TextHitInfo, WheelCallback, WheelEvent,
    cancel_pending_text_selection_request, check_and_clear_input_handled,
    clear_configuration_change_handler, clear_handlers, clear_keyboard_interceptor,
    clear_paste_interceptor, clear_selection_callback, clear_selection_snapshot,
    clear_selection_sync_callback, click_ancestors, click_link, dismiss_key, dismiss_key_composing,
    dispatch_app_key, dispatch_configuration_change, dispatch_dismiss, dispatch_event,
    dispatch_file_drop_event, dispatch_files_drop_event, dispatch_input_event,
    dispatch_key_handler, dispatch_key_handler_chain, dispatch_key_interceptor,
    dispatch_keyboard_event, dispatch_paste_event, dispatch_popup_key, dispatch_selection,
    dispatch_wheel_handler, dispatch_wheel_handler_chain, drag_follows_pointer,
    find_click_ancestor, finish_drag, finish_drag_for_button, fire_selection_sync,
    forget_press_pointer, get_click_context, get_input_context, get_modifier_state,
    get_saved_selection, has_files_drop_handler, has_key_handler, has_paste_interceptor,
    has_wheel_handler, heal_missed_release, is_drag_ghost_visible, note_fresh_key_press,
    note_pointer_press, note_press_pointer, notify_element_drag_ended, notify_focus_moved,
    notify_window_blurred, offer_popup_key, on_app_key, on_element_drag_end,
    peek_pending_text_selection_request, pending_focus_request_needs_layout, post_focus_request,
    post_release_request, post_text_selection_request, push_dismiss_handler,
    push_dismiss_handler_within, push_key_handler, push_popup_key_handler, push_widget_key_handler,
    query_selection_ranges, register_file_drop_handler, register_files_drop_handler,
    register_handler, register_input_handler, register_key_handler, register_wheel_handler,
    request_focus, request_focus_with, reset_drag_ghost_visibility, restore_drag_ghost,
    save_selection_snapshot, set_click_ancestors, set_click_context, set_click_link,
    set_configuration_change_handler, set_input_context, set_keyboard_interceptor,
    set_modifier_state, set_paste_interceptor, set_selection_callback, set_selection_sync_callback,
    suppress_drag_ghost, take_pending_focus_request, take_pending_focus_steps,
    take_pending_text_selection_requests, take_popup_key, update_drag, update_drag_with_button,
};

// Re-export DOM types for fine-grained rendering
pub use dom::{
    Cached, DomContent, DomDocument, DomFocus, DomLayout, DomScroll, DomTree, DomUpdate, IntoNode,
    NodeHandle, NodeId, RenderScope, ScopeId, SelectionDirection, StyleProp, UpdateBatch,
    clear_render_scope, has_render_scope, normalize_property_name, reactive_component_dom,
    serialize_declarations, set_render_scope, split_declarations, try_with_render_scope,
    with_render_scope,
};

use std::cell::RefCell;

/// Resolve spacing scale values to CSS custom properties.
///
/// Maps `xs`, `sm`, `md`, `lg`, `xl` to `var(--rinch-spacing-{value})`.
/// Other values are passed through unchanged.
///
/// Used by macro-generated code for style shorthand props (e.g., `p: "md"`, `m: "xl"`).
pub fn resolve_spacing(value: &str) -> String {
    resolve_spacing_str(value).to_string()
}

/// [`resolve_spacing`] without the copy: the custom property a spacing-scale
/// keyword stands for, else `value` itself. What a re-rendering component's
/// reactive style shorthand writes (#3389). Generated code only.
#[doc(hidden)]
pub fn resolve_spacing_str(value: &str) -> &str {
    spacing_var(value).unwrap_or(value)
}

/// The CSS custom property a spacing-scale keyword (`xs`, `sm`, `md`, `lg`,
/// `xl`) stands for, or `None` for any other value: [`resolve_spacing`]
/// without the allocation.
pub(crate) fn spacing_var(value: &str) -> Option<&'static str> {
    Some(match value {
        "xs" => "var(--rinch-spacing-xs)",
        "sm" => "var(--rinch-spacing-sm)",
        "md" => "var(--rinch-spacing-md)",
        "lg" => "var(--rinch-spacing-lg)",
        "xl" => "var(--rinch-spacing-xl)",
        _ => return None,
    })
}

// ============================================================================
// Thread-Local Effect Storage
// ============================================================================

/// Stored Effects that need to live for the app lifetime.
/// Used by Show/For components to keep their condition-watching Effects alive.
struct StoredEffect {
    #[allow(dead_code)]
    effect: Effect,
}

thread_local! {
    /// Effects stored globally - kept alive for the app lifetime.
    static STORED_EFFECTS: RefCell<Vec<StoredEffect>> = const { RefCell::new(Vec::new()) };
}

/// Store an effect so it lives for the app lifetime.
///
/// Used by fine-grained Show/For components to keep their condition-watching
/// Effects alive even though they're not attached to a specific RenderScope.
#[deprecated(note = "Attach effects to a RenderScope instead of storing globally")]
pub fn store_effect(effect: Effect) {
    STORED_EFFECTS.with(|e| {
        e.borrow_mut().push(StoredEffect { effect });
    });
}

/// Clear all stored effects.
///
/// Called on app shutdown or when resetting the application state.
pub fn clear_stored_effects() {
    STORED_EFFECTS.with(|e| e.borrow_mut().clear());
}

/// Get the number of stored effects (for debugging).
pub fn stored_effect_count() -> usize {
    STORED_EFFECTS.with(|e| e.borrow().len())
}

// Thread-local storage for the current theme (for snapshot creation)
#[cfg(feature = "theme")]
thread_local! {
    static CURRENT_THEME: RefCell<Option<ThemeCss>> = const { RefCell::new(None) };
    /// Bumped every time [`set_current_theme`] actually changes the slot.
    static CURRENT_THEME_CSS_GENERATION: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Set the current theme: its head CSS and its component sheets (#3315).
///
/// Setting an equal theme again changes nothing, including the
/// [generation](current_theme_css_generation).
#[cfg(feature = "theme")]
pub fn set_current_theme(theme: Option<ThemeCss>) {
    let changed = CURRENT_THEME.with(|slot| {
        let mut slot = slot.borrow_mut();
        if *slot == theme {
            false
        } else {
            *slot = theme;
            true
        }
    });
    if changed {
        CURRENT_THEME_CSS_GENERATION.with(|g| g.set(g.get().wrapping_add(1)));
        // The hosts read this slot only when a signal-change callback tells
        // them to, and a batch that wrote no signal calls none (issue #234).
        crate::reactive::note_host_change();
    }
}

/// Set the current theme to this CSS alone, with no component sheets.
///
/// Setting the same CSS again changes nothing, including the
/// [generation](current_theme_css_generation).
#[cfg(feature = "theme")]
pub fn set_current_theme_css(css: Option<String>) {
    set_current_theme(css.map(ThemeCss::from_text));
}

/// A counter that moves whenever the current theme changes.
///
/// The cheap way to ask "has the theme changed since I last looked?" without
/// cloning and comparing the theme on every signal flush.
#[cfg(feature = "theme")]
pub fn current_theme_css_generation() -> u64 {
    CURRENT_THEME_CSS_GENERATION.with(|g| g.get())
}

/// The current theme, its component sheets separate from its head (#3315):
/// what a document that installs component sheets on demand reads.
#[cfg(feature = "theme")]
pub fn get_current_theme() -> Option<ThemeCss> {
    CURRENT_THEME.with(|slot| slot.borrow().clone())
}

/// The current theme's whole text, the head followed by every component
/// sheet it includes ([`ThemeCss::full_text`]): what a backend that installs
/// it all at once (the web) reads.
#[cfg(feature = "theme")]
pub fn get_current_theme_css() -> Option<String> {
    CURRENT_THEME.with(|slot| slot.borrow().as_ref().map(ThemeCss::full_text))
}
