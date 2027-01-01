//! The `RinchApp` struct: the platform-agnostic state of one window's
//! document. Its methods live in the modules beside this one, by
//! responsibility.

use super::*;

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
    #[cfg(gpu_frames)]
    pub(super) split: SplitPaint,
    /// Software painter (reused across frames). Uses tiny-skia for CPU rendering.
    #[cfg(software_shell)]
    pub(crate) skia_painter: Option<TinySkiaPainter>,
    /// Which pixels `skia_painter` holds: changed by every
    /// [`Self::build_pixels`] that changed one (#2698), so a window's
    /// surface that was given this number already shows them.
    #[cfg(software_shell)]
    pub(super) pixels_generation: u64,
    /// What each recent generation of `skia_painter`'s pixels changed, so a
    /// present copies only that (#3312).
    #[cfg(software_shell)]
    pub(crate) pixels_log: pixels_log::PixelsLog,
    /// Current cursor position.
    pub(crate) cursor_pos: Option<(f32, f32)>,
    /// Which pointer the press gestures below belong to.
    pub(crate) press_pointer: press_pointer::PressPointer,
    /// Active scrollbar drag state.
    pub(crate) scrollbar_drag: Option<ScrollbarDrag>,
    /// A pointer drag on a native range input (#3730, `range_drag`).
    pub(crate) range_drag: Option<range_drag::RangeDrag>,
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
    #[cfg(damage_frames)]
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
    #[cfg(damage_frames)]
    pub(crate) last_ghost_rect: Option<peniko::kurbo::Rect>,
    /// The framebuffer rect the inspect highlight covered in the frame on
    /// screen, in device pixels — the ghost's twin, for the same reason: no
    /// DOM node owns those pixels, so the frame that moves or drops the
    /// highlight is told where it was.
    #[cfg(damage_frames)]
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
    /// See `take_ime_restart`.
    #[cfg(any(feature = "windowing", feature = "embed", test))]
    pub(crate) ime_restart: bool,
    /// The last composition an editor ended itself, and when: see `is_ime_echo`.
    #[cfg(feature = "windowing")]
    pub(crate) ime_echo: Option<(String, Instant)>,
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
    /// Bumped by every [`Self::write_input_cursor_to_dom`] — the one place a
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
    /// Raw surface input (#3893): `app/raw_host.rs`.
    pub(crate) raw: raw_host::RawHost,
    /// The element the last `focus` event was fired on, and no `blur` since
    /// (issue #2731): the active element while the window has the keyboard,
    /// `None` while it does not. [`Self::fire_focus_events`] fires the events
    /// that bring it up to date.
    pub(crate) announced_focus: Option<u64>,
    /// `autofocus` is still to be applied to the mounted document (#2731):
    /// set at mount, taken by the first focus drain that has a fresh layout.
    pub(crate) autofocus_pending: bool,
    /// A mount is settling its bounds readers: scroll requests stay queued for
    /// the first frame (#4011).
    pub(crate) hold_scroll_requests: bool,
    /// The on-screen keyboard over the window, and the field it must not
    /// cover (`app/keyboard_inset.rs`).
    #[cfg(any(feature = "windowing", test))]
    pub(super) keyboard: keyboard_inset::Keyboard,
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
    /// that release go to that surface wherever they are. One per pointer, so
    /// two fingers can each hold one. Ended without a release by the
    /// missed-release heal and a `PointerCancel` (`release_surface_captures`),
    /// or when its surface goes away (`prune_surface_captures`).
    pub(crate) surface_captures: Vec<SurfaceCapture>,
    /// The other presses surfaces heard: of another button while their
    /// pointer was already held (a chord, #1087). They hold no pointer; each
    /// waits for its own release, which its surface hears wherever it is, and
    /// ends as a capture does without one.
    pub(crate) surface_chords: Vec<SurfaceCapture>,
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
    /// Scroll snapping's gestures (#3630): the snap containers a gesture is
    /// moving, and what each waits for before it rests.
    pub(crate) snap_gestures: scroll_snap::SnapGestures,
    /// Whether the window can be seen, and when an animation tick last drew
    /// (#3328, #3329): see `animation_clock`.
    pub(crate) animation_clock: animation_clock::AnimationClockState,
    /// Whether F12 reaches DevTools (#2689).
    pub(crate) devtools_keys: devtools_keys::DevToolsKeys,
    /// Whether rinch had no use for the last `KeyDown` (#3062): see
    /// [`RinchApp::key_down_unused`].
    pub(crate) key_down_unused: bool,
    /// The physical key being dispatched and the held key rinch used:
    /// `key_code.rs`.
    pub(crate) key_codes: key_code::KeyCodes,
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
