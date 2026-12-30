//! What the host tells the context and asks it between frames: size, scale,
//! occlusion, theme, game viewports, input ownership, IME, window requests,
//! fonts and devtools.

use super::*;

impl RinchContext {
    /// Notify rinch the window was resized.
    ///
    /// Call this when the game window size changes. Dimensions are in
    /// physical pixels.
    ///
    /// It lays the document out, so inside a batch (a timer callback is one)
    /// it ends the batch so far, as [`update`](Self::update) does, and the
    /// effects of your own earlier writes run inside this call (#3987). So
    /// those effects must not borrow what you hold across it, this context
    /// first of all; call [`flush_pending_effects()`](rinch_core::flush_pending_effects)
    /// before you borrow it if they do.
    pub fn resize(&mut self, width: u32, height: u32) {
        rinch_core::reactive::outside_batch(|| self.run_resize(width, height));
    }

    /// [`Self::resize`], with no batch open.
    fn run_resize(&mut self, width: u32, height: u32) {
        let width = width.max(1);
        let height = height.max(1);
        self.size = (width, height);
        // Layout is resolved in logical (CSS) pixels — `update` already uses
        // `logical_size()` for exactly this, and paint scales the result back up
        // by `scale_factor`. Re-laying out at the physical size here made the
        // document `scale_factor` times too wide until the next signal change.
        let (lw, lh) = rinch_platform::to_logical((width, height), self.scale_factor);
        // The host's size is the surface's; laid out at the logical size,
        // both published in one batch, as a desktop window's `Resized` does
        // (for a host that turned publishing on).
        self.app.set_surface_size((width, height));
        self.app.window_resized(lw, lh);
    }

    /// Tell rinch whether the host's window can be seen: `true` when it is
    /// minimized, fully covered or otherwise hidden (#3328). While it is,
    /// CSS animations and transitions do not tick, `update` asks for no
    /// frame for them and [`next_wake`](RinchContext::next_wake) holds no
    /// wake for them; the first `update` after `set_occluded(false)` catches
    /// them up to the time then, as a browser does for a tab shown again.
    /// `set_occluded(false)` itself asks for nothing: call `update` after it
    /// (the host's next frame), which answers `RequestRedraw` for that
    /// catch-up frame.
    /// `rinch::set_animate_while_hidden(true)` keeps them running instead.
    pub fn set_occluded(&mut self, occluded: bool) {
        self.app.set_occluded(occluded);
    }

    /// Update the display scale factor (DPI).
    ///
    /// Pushes the new scale into Stylo's `device_pixel_ratio` (issue #211),
    /// marking the document style-dirty when the value changed — the next
    /// [`update`](RinchContext::update) re-resolves at the new logical size
    /// (physical size ÷ scale), so `resolution`-gated styles and the layout
    /// viewport change together.
    ///
    /// For a host that turned publishing on, the scale, the new logical size
    /// and the host's size go out in one batch: `rinch::window`'s readers of
    /// them run once.
    pub fn set_scale_factor(&mut self, scale: f64) {
        self.scale_factor = scale;
        let (lw, lh) = rinch_platform::to_logical(self.size, scale);
        self.app.set_window_logical_size(lw, lh);
        self.app.set_device_pixel_ratio(scale);
    }

    /// Replace this context's theme at runtime.
    ///
    /// Regenerates the per-document theme CSS from `theme` and restyles this
    /// context's document on its next [`update`](RinchContext::update). Other
    /// concurrent contexts — and a mounted shell/web root following the
    /// thread-global theme — are untouched (issue #138).
    ///
    /// A theme with `follow_color_scheme` on is generated again when
    /// [`rinch::color_scheme`](crate::color_scheme()) changes, on the
    /// `update` after (#3277). rinch reads no system scheme for an embedding
    /// host: tell it with [`rinch::set_system_color_scheme`](crate::set_system_color_scheme).
    ///
    /// **Caveat:** an embedded `ThemeProvider` component with a reactive
    /// `dark_mode_fn`/`primary_color_fn` writes the *thread-global* theme slot,
    /// which embed contexts deliberately ignore — this method is the supported
    /// path for changing an embedded context's theme.
    #[cfg(feature = "theme")]
    pub fn set_theme(&mut self, theme: &ThemeProviderProps) {
        self.app.set_owned_theme_props(theme);
        // Wake the next update() — resolve_and_repaint detects the owned-CSS
        // change against its cached last_theme_key and does the full restyle,
        // exactly like the shell's thread-slot comparison path.
        self.dirty.store(true, Ordering::Release);
    }

    /// No-op when the theme feature is disabled.
    #[cfg(not(feature = "theme"))]
    pub fn set_theme(&mut self, _theme: &ThemeProviderProps) {}

    /// Query the layout rect of a [`GameViewport`] component by name.
    ///
    /// Returns the absolute position and size in logical pixels, or `None`
    /// if no viewport with that name exists.
    pub fn viewport_rect(&self, name: &str) -> Option<LayoutRect> {
        self.app.viewport_rect(name).map(|(x, y, w, h)| LayoutRect {
            x,
            y,
            width: w,
            height: h,
        })
    }

    /// Returns `true` if the point `(x, y)` (in logical pixels) hits a
    /// rinch UI element rather than a [`GameViewport`] hole.
    ///
    /// When this returns `true`, the game should let rinch handle the
    /// input. When `false`, the game should handle it (e.g. camera,
    /// gameplay).
    pub fn wants_mouse(&self, x: f32, y: f32) -> bool {
        let Some(doc) = self.app.doc() else {
            return false;
        };
        let d = doc.borrow();

        // Hit-test the rinch DOM
        let Some(hit_node_id) = hit_test(&d.tree, x, y) else {
            return false;
        };

        // Walk up from the hit node — if we find a data-viewport attribute,
        // the click is in the game area, not rinch UI.
        let mut current = Some(hit_node_id);
        while let Some(id) = current {
            if let Some(node) = d.tree.get(id) {
                if node.attributes().contains_key("data-viewport") {
                    return false;
                }
                current = node.parent;
            } else {
                break;
            }
        }

        true
    }

    /// Returns `true` if a text input, contenteditable, or a generic
    /// focusable node that registered its own key handling
    /// ([`FocusEntry::on_key`](crate::focus_registry::FocusEntry::on_key),
    /// issue #228) is focused.
    ///
    /// When this returns `true`, the game should route keyboard events to
    /// rinch instead of handling them as game input.
    ///
    /// **A plain `<button>` or `<a href>` the user just clicked does *not*
    /// count** (issue #548), until a key reaches rinch while it has the
    /// focus: that key gives it the `:focus-visible` ring, as in Chrome, and
    /// from then on it counts as a Tab-focused one does (#3749). A host that
    /// asks this before handing rinch a key never gives it that key. Such a tag is focusable with no `tabindex`
    /// needed (issue #252), so a mouse click alone claims rinch's keyboard
    /// focus — but with no registered [`on_key`][k], the button only ever
    /// consumes Enter/Space through the runtime's own activation path, and
    /// that is not reason enough for a host to give up its own Esc/hotkey
    /// handling. A *registered* generic node — a custom widget that reads
    /// arrow keys or its own shortcuts via `on_key` — still counts, Tab-focused
    /// or mouse-clicked alike: the runtime cannot tell you which keys it
    /// wants without seeing them. See
    /// [`RinchApp::has_focused_key_consumer`](crate::app::RinchApp::has_focused_key_consumer)
    /// for that half on its own, and
    /// [`RinchApp::has_focused_node`](crate::app::RinchApp::has_focused_node) for
    /// "is *any* generic node focused" if you need the coarser question for
    /// something else (it is the wrong one for this).
    ///
    /// [k]: crate::focus_registry::FocusEntry::on_key
    pub fn wants_keyboard(&self) -> bool {
        self.app.has_focused_input()
            || self.app.has_focused_contenteditable()
            || self.app.has_focused_key_consumer()
    }

    /// The IME state the focused target wants: whether the host's platform
    /// input method should be on, and where its candidate box goes, in
    /// **logical** pixels of this context (multiply by the scale factor for
    /// physical). The same answer the desktop shell applies to its window
    /// after every event-loop turn: on for a focused `<input>`/`<textarea>`,
    /// an editor that is not read-only, or a node registered with
    /// [`FocusEntry::on_ime`](crate::focus_registry::FocusEntry::on_ime); off
    /// for anything else and while the host reported the window blurred
    /// (`PlatformEvent::WindowFocus(false)`). The caret area is where the caret
    /// is painted, a field's horizontal scroll and transforms included.
    ///
    /// This is a different question from [`wants_keyboard`](Self::wants_keyboard):
    /// a node that reads keys but takes no text wants the keyboard and no IME.
    pub fn ime_state(&self) -> ImeState {
        self.app.ime_state()
    }

    /// The request that brings the host's input method from what this method
    /// last reported to [`ime_state`](Self::ime_state), or `None` when nothing
    /// changed. Call it after each [`update`](Self::update) and apply the
    /// answer: [`ImeChange::Enable`] / [`ImeChange::Disable`] switch the
    /// platform input method on or off, [`ImeChange::Update`] moves its
    /// candidate box. It is the decision the desktop shell makes for its
    /// window, so a host that applies every answer tracks the IME as a desktop window
    /// does. Composition comes back in through [`update`](Self::update) as
    /// `PlatformEvent::Ime` events, which go to the focused target.
    ///
    /// An editor that committed its composition itself (a press elsewhere, its
    /// `finish_composition`) asks for a `Disable`, and the next call for the
    /// `Enable`, so the input method drops what it was composing.
    pub fn take_ime_change(&mut self) -> Option<ImeChange> {
        let desired = self.app.ime_state();
        if self.app.take_ime_restart() {
            return self.ime_reported.restart_to(desired);
        }
        self.ime_reported.change_to(desired)
    }

    /// The requests this context's code made of its window since the last
    /// call, oldest first: what [`rinch::windows`](mod@crate::windows),
    /// [`set_window_title`](crate::window::set_window_title) and
    /// [`rinch::exit`](crate::exit) ask for (a title, show and hide, a size,
    /// exit, …), the same [`WindowRequest`] `rinch::testing`'s `TestApp`
    /// reports. A context has no window of rinch's, so nothing is applied:
    /// the host may honour each for its own window, or ignore it.
    ///
    /// Only this context's: another context's requests are its own, and a
    /// request made outside any context's code goes to a desktop runtime if
    /// one runs in the process, and is dropped if none was ever made.
    #[cfg(feature = "windowing")]
    pub fn take_window_requests(&mut self) -> Vec<WindowRequest> {
        window_requests::take(self.app.doc_key())
    }

    /// Register font data for text rendering **after** the initial mount.
    ///
    /// Useful in environments without system fonts (e.g. WASM, embedded).
    /// The font applies to subsequent layout/paint passes, not the mount that
    /// already happened inside [`new`](RinchContext::new). To have glyphs on the
    /// **first** frame — which is mandatory on wasm/WebGPU, where there is no
    /// system fallback font — supply the font via
    /// [`RinchContextConfig::fonts`] instead.
    ///
    /// The data should be a TrueType (`.ttf`) or OpenType (`.otf`) font file,
    /// `'static` or owned ([`FontData`]); an owned face lives as long as this
    /// context and is dropped with it (#2101). What the face answers to is
    /// as for [`RinchContextConfig::fonts`]: it changes no generic slot the
    /// platform (or an earlier face) already fills (#2102).
    pub fn register_font(&mut self, data: impl Into<FontData>) {
        self.app.register_font_data(data);
    }

    /// Register a face and the generics it **claims** ([`AppFont`]): the
    /// embed's form of [`App::fonts`](crate::App::fonts), for a face that is
    /// to answer `sans-serif` (or `serif`, `monospace`) ahead of what the
    /// platform maps there. The claim is explicit; plain font data never
    /// takes a generic slot from the platform.
    ///
    /// Like [`register_font`](RinchContext::register_font), it reaches the
    /// mounted document and applies to the layout passes after it; text laid
    /// out by the mount inside [`new`](RinchContext::new) is re-measured
    /// against it then.
    pub fn register_app_font(&mut self, font: AppFont) {
        self.app.register_app_font(font);
    }

    /// Whether the UI needs a repaint.
    ///
    /// Useful for game engines that want to skip rendering unchanged frames.
    /// True while a wheel glide (#2287) runs: each `update` moves it a
    /// frame's worth, so a host that updates only when this says so keeps it
    /// going. True while something waits for this thread's next `update`: a
    /// timer that came due, a [`Signal::send`](rinch_core::Signal::send).
    pub fn needs_update(&self) -> bool {
        self.dirty.load(Ordering::Acquire)
            // `dirty` is set when a batch ends; one still open owes a frame too.
            || rinch_core::reactive::batch_wrote()
            || rinch_core::main_callbacks_pending()
            || self.app.has_dirty_nodes()
            || self.app.has_deferred_work()
            || crate::render_surface::inline_surfaces_dirty(&self.surface_ids)
            || crate::render_surface::surfaces_want_frame(&self.surface_ids)
            // A wheel glide (#2287) moves a frame's worth at each `update`.
            || self.app.wheel_scroll_animating()
            || self
                .next_wake()
                .is_some_and(|t| rinch_platform::Instant::now() >= t)
    }

    /// Tell rinch the pointer left the UI's surface (the window, or the
    /// region of it the host routes to rinch): the same as passing
    /// [`PlatformEvent::MouseLeft`] to [`update`](Self::update), now. A host
    /// must report it one way or the other, or what the pointer was over
    /// stays `:hover`, never hears its `onmouseleave` (issue #2672), and a
    /// `title` tooltip (issue #1646) shown or waiting when the pointer left
    /// stays until the next press, key or move. Returns whether a frame is
    /// owed (a shown tooltip went, or a `:hover` style changed).
    ///
    /// To turn tooltips off altogether, call
    /// `app_mut().set_title_tooltips(false)`.
    pub fn pointer_left(&mut self) -> bool {
        let shown = self.app.title_tooltip_text().is_some();
        let actions = self
            .app
            .handle_event(PlatformEvent::MouseLeft, self.size, self.scale_factor);
        shown || actions.contains(&AppAction::RequestRedraw)
    }

    /// Turn the built-in DevTools key on (the default in a debug build) or off
    /// (issue #2689): F12, which rinch's key fallback answers with
    /// `AppAction::ToggleDevTools` when nothing in the UI claimed the key
    /// (with the `windowing` feature only). A host that has no DevTools to
    /// open turns it off so F12 is not consumed and goes on to the rest of
    /// rinch's key handling. `RINCH_DEVTOOLS=on|off` in the environment still
    /// wins. The same as `app_mut().set_devtools(enabled)`.
    pub fn set_devtools(&mut self, enabled: bool) {
        self.app.set_devtools(enabled);
    }

    /// Access the underlying `RinchApp` for advanced use cases.
    pub fn app(&self) -> &RinchApp {
        &self.app
    }

    /// Mutable access to the underlying `RinchApp`.
    pub fn app_mut(&mut self) -> &mut RinchApp {
        &mut self.app
    }

    pub(super) fn logical_size(&self) -> (f32, f32) {
        let (w, h) = rinch_platform::to_logical(self.size, self.scale_factor);
        (w as f32, h as f32)
    }
}
