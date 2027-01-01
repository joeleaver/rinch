//! Creating a `RinchApp`, and reaching its document.

use super::*;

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
            #[cfg(gpu_frames)]
            split: SplitPaint::default(),
            #[cfg(software_shell)]
            skia_painter: None,
            #[cfg(software_shell)]
            pixels_generation: 0,
            #[cfg(software_shell)]
            pixels_log: Default::default(),
            cursor_pos: None,
            press_pointer: Default::default(),
            scrollbar_drag: None,
            range_drag: None,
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
            #[cfg(damage_frames)]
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
            #[cfg(damage_frames)]
            last_ghost_rect: None,
            #[cfg(damage_frames)]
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
            #[cfg(any(feature = "windowing", feature = "embed", test))]
            ime_restart: false,
            #[cfg(feature = "windowing")]
            ime_echo: None,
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
            raw: Default::default(),
            announced_focus: None,
            autofocus_pending: false,
            hold_scroll_requests: false,
            #[cfg(any(feature = "windowing", test))]
            keyboard: Default::default(),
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
            surface_chords: Vec::new(),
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
            snap_gestures: Default::default(),
            animation_clock: Default::default(),
            devtools_keys: Default::default(),
            key_down_unused: false,
            key_codes: Default::default(),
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

    /// Access the document (if mounted).
    pub fn doc(&self) -> Option<&Rc<RefCell<RinchDocument>>> {
        self.doc.as_ref()
    }
}
