//! Creating a [`RinchContext`], the per-frame [`update`](RinchContext::update),
//! and its performance counters.

use super::*;

impl RinchContext {
    /// Create and mount a rinch UI.
    ///
    /// The component function runs immediately, building the initial DOM.
    /// Call this once during game initialization.
    ///
    /// The context stays on the thread that creates it, which becomes an
    /// **interface thread**: signals made on it belong to it, and its timers and
    /// the answers to what it starts arrive in this context's
    /// [`update`](Self::update). A process may run several, each on a thread of
    /// its own, beside a window or without one; none waits for another (#3895).
    /// A host that sleeps between frames asks to be woken with
    /// [`set_waker`](Self::set_waker).
    ///
    /// On wasm32 it also installs the browser's timer backend and task
    /// scheduler (issue #1956), so `set_timeout`, `sleep` and `spawn_local`
    /// work with no `rinch-web` root on the page. A timer armed *before* the
    /// first context is created needs `rinch::install_web_runtime()` first.
    ///
    /// It may be called from a timer, a task, an event handler or inside a
    /// [`batch`](rinch_core::batch) of your own (#3987): as with
    /// [`update`](Self::update), the batch so far ends, so the first layout
    /// sees every write made while mounting, the effects of your own earlier
    /// writes run inside this call (they must not borrow what you hold across
    /// it), and what the batch writes afterwards is batched again.
    pub fn new<F>(config: RinchContextConfig, component: F) -> Self
    where
        F: FnOnce(&mut RenderScope) -> NodeHandle + 'static,
    {
        rinch_core::reactive::outside_batch(|| Self::create(config, component))
    }

    /// [`Self::new`], with no batch open.
    fn create<F>(config: RinchContextConfig, component: F) -> Self
    where
        F: FnOnce(&mut RenderScope) -> NodeHandle + 'static,
    {
        // Make this an interface thread, with a queue and timers of its own
        // (#3895), and the main one if the process has none. Before the app is
        // made: what it starts on other threads is answered here.
        //
        // Dispatcher first: a worker send between the two would otherwise find
        // a main thread registered and no dispatcher, and panic (issue #172).
        // `_if_unset` so a context created inside a desktop app never displaces
        // the shell's dispatcher, which additionally wakes the winit event loop.
        //
        // Both before the mount (issue #1032, the CI failure of #1663): while no
        // main thread is registered `is_main_thread()` answers `true` on every
        // thread, so a timer armed by the component that came due before the
        // mount finished hopped to "the main thread" inline on the
        // `rinch-timer` thread, found nothing parked there, and was lost.
        rinch_core::set_cross_thread_dispatcher_if_unset(queue_on_main_thread);
        rinch_core::register_main_thread();

        let mut app = RinchApp::new(component);

        // Spellcheck is on by default in an embedded UI too (#2862), unless
        // the host configured it (`rinch::spellcheck::configure`, before or
        // after this) — the settings are the thread's, shared by every
        // context on it. Nothing is loaded until a field is used.
        if rinch_spell::runtime::config().is_none() {
            rinch_spell::runtime::set_config(rinch_spell::runtime::SpellcheckConfig::default());
        }

        // Per-document theme (issue #138): generate this context's CSS from its
        // own config and hand it to the app before mount. The thread-global
        // theme slot is never touched — creating a second context can no longer
        // restyle a concurrent one (or a mounted shell/web root).
        #[cfg(feature = "theme")]
        {
            let default = ThemeProviderProps::default();
            app.set_owned_theme_props(config.theme.as_ref().unwrap_or(&default));
        }
        let _ = &config.theme; // suppress unused warning when theme feature is off

        // Namespace this context's stores/contexts under its document's
        // doc_key: two contexts creating the same store type no longer
        // overwrite each other, and lookups fall back to the thread-global
        // root 0 for stores created outside any context (issue #136).
        app.scope_context_to_doc = true;

        // Register any pre-mount fonts BEFORE mounting so the initial layout/paint
        // pass has glyphs (essential on wasm, which has no system fonts). These are
        // drained onto the document's render font context during mount_component.
        for font in &config.fonts {
            app.register_font_data(font.clone());
        }

        let width = config.width.max(1);
        let height = config.height.max(1);
        let scale_factor = config.scale_factor;

        // In a browser, the timer backend and task scheduler (issue #1956).
        // Native rinch-core has a timer thread of its own; a browser has no
        // threads, so without this a `set_timeout` (and a `sleep`, and every
        // `rinch-ws` / `rinch-rtc` timer) armed by this context's UI never
        // fired unless the page also mounted a `rinch-web` root, and a
        // `spawn_local` task was polled only by the next `update()`'s drain of
        // the main-thread queue. Now tasks are polled in a microtask, as under
        // `rinch-web`. Before the mount, so the component's own timers are
        // scheduled. Not the poll drain: `update()` does that once a frame,
        // and a second drain would sample every-frame polls twice.
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        crate::web_runtime::install_web_scheduling();

        // Mount the component (builds DOM, runs initial layout) at the
        // *logical* viewport — `width`/`height` are physical (see
        // `rinch_platform::to_logical`). The display scale goes in first so
        // the initial style resolution sees the right `device_pixel_ratio`
        // (issue #211).
        // The host's size is physical: it is the surface's own
        // (`window_physical_size`, published once the host turns publishing
        // on).
        app.set_surface_size((width, height));
        app.set_device_pixel_ratio(scale_factor);
        let (logical_w, logical_h) = rinch_platform::to_logical((width, height), scale_factor);
        // What the component's code asks of its window, from its first line,
        // is this context's for its host to read (#2801).
        #[cfg(feature = "windowing")]
        window_requests::mounting(|| {
            app.mount_component(logical_w as f32, logical_h as f32);
            app.doc_key()
        });
        #[cfg(not(feature = "windowing"))]
        app.mount_component(logical_w as f32, logical_h as f32);
        // On wasm32 the mount's image loads were only queued (a loader is app
        // code, not run inside the document's borrow): run them now, and lay
        // out again so the pictures they answer are in the first frame. A
        // background is requested by that layout's cascade, hence the loop.
        // Nothing is queued on native, where loads have threads of their own.
        for _ in 0..2 {
            if !rinch_dom::image_cache::run_queued_loads() {
                break;
            }
            app.resolve_and_repaint(logical_w as f32, logical_h as f32);
        }

        // Subscribe to signal changes so the game loop can detect dirty state.
        // A guard-based subscription (not the legacy single slot): each context
        // observes independently, so N contexts can coexist (issue #134).
        let dirty = Arc::new(AtomicBool::new(false));
        let dirty_clone = dirty.clone();
        let signal_change_sub = rinch_core::subscribe_signal_change(move || {
            dirty_clone.store(true, Ordering::Release);
        });

        Self {
            app,
            size: (width, height),
            scale_factor,
            dirty,
            next_wake: None,
            ime_reported: ImeState::default(),
            surface_ids: Vec::new(),
            surface_passes: 0,
            sliced_stamp: 0,
            overlay_geometry: None,
            host_textures: Default::default(),
            waker: None,
            _signal_change_sub: signal_change_sub,
        }
    }

    /// Call `wake` when something arrives for this context's thread while it is
    /// not in [`update`](Self::update): a timer that came due, a
    /// [`Signal::send`](rinch_core::Signal::send), an answer from a worker.
    ///
    /// For a host that sleeps between frames instead of calling `update` at a
    /// steady rate. `wake` runs on the thread the thing came from, so it should
    /// only tell this one to run its next `update` (unpark it, post to its event
    /// loop) and never block. It is called at most once until the next `update` or
    /// [`needs_update`](Self::needs_update), and at once if something is waiting
    /// already. A second call replaces the
    /// first. The caret's blink and glides are times to come rather than
    /// arrivals: see [`next_wake`](Self::next_wake).
    ///
    /// What arrives is the thread's, so with several contexts on one thread each
    /// one's waker is called.
    pub fn set_waker(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        // The new one first, so nothing falls between the two.
        self.waker = Some(rinch_core::add_host_waker(wake));
    }

    /// Process input events and update layout. Call once per frame.
    ///
    /// Returns actions the game should handle (e.g. `SetCursor`, `Exit`).
    /// Input events that rinch doesn't consume are ignored.
    ///
    /// Also runs the housekeeping the desktop event loop does each turn,
    /// including the focused editor's caret blink: an event-driven host should
    /// call `update` again at [`next_wake`](RinchContext::next_wake) even with
    /// no input.
    ///
    /// It may be called from a timer, a task, an event handler or inside a
    /// [`batch`](rinch_core::batch) of your own, and does there what it does in
    /// your main loop (#3962): the batch so far ends, so the frame shows its
    /// writes and its effects run now, and what the batch writes afterwards is
    /// batched again. (Not in an effect's body or a memo's computation while a
    /// batch is open: effects cannot run there, and wait for the batch.)
    ///
    /// Those effects run inside this call. If your context is in a `RefCell`
    /// and an effect borrows it, then in a timer or batch
    /// `n.set(1); ctx.borrow_mut().update(&[])` panics with `BorrowMutError`.
    /// Call [`flush_pending_effects`](rinch_core::flush_pending_effects) after
    /// the writes and before the borrow.
    pub fn update(&mut self, events: &[PlatformEvent]) -> Vec<AppAction> {
        rinch_core::reactive::outside_batch(|| self.run_update(events))
    }

    /// [`Self::update`], with no batch open.
    fn run_update(&mut self, events: &[PlatformEvent]) -> Vec<AppAction> {
        let _in_context = rinch_core::worker_loop::InContext::new();
        let mut all_actions = Vec::new();

        // One `update` (plus the `scene` that follows it) is one performance
        // frame: close the previous one before this one's work starts.
        self.app.end_perf_frame();

        // Run the per-frame housekeeping the desktop runtime does ahead of each
        // paint, in the same order it does.
        //
        // Closures a background thread queued — `Signal::send()`,
        // `update_send()`, `run_on_main_thread()`, a fired `set_timeout`, an
        // `rinch-http`/`rinch-ws` completion — run first (issue #172). Then due
        // polled signals fire before anything reads them; without this an
        // embedded context never drained the registry at all, so a `poll_signal`
        // created inside a `RinchContext` never fired even once (issue #141).
        //
        // Draining before the events is deliberate: a queued write, a poll write
        // and an event handler can all dirty the tree, and this ordering lets the
        // single layout pass below absorb all of them.
        rinch_core::drain_main_callbacks();
        rinch_core::reactive::drain_polls();
        // Work a background thread sent the app itself — a plain `<input>`
        // paste whose clipboard read answered (issue #328) — lands with the
        // queued writes, before this frame's events.
        let deferred_ran = self.app.run_deferred_work() > 0;

        // Process each event
        for event in events {
            let actions = self
                .app
                .handle_event(event.clone(), self.size, self.scale_factor);
            all_actions.extend(actions);
        }

        // Blink the focused editor's caret (issue #331) — the tick desktop runs
        // after every event-loop turn. Ahead of the layout pass below, so the
        // toggle's style write is resolved in this same update.
        if self.tick_caret_blink() && !all_actions.contains(&AppAction::RequestRedraw) {
            all_actions.push(AppAction::RequestRedraw);
        }

        // A `RenderSurface` frame submitted since the last scene — from its
        // render callback's previous run, another thread, a decoder — is
        // something to draw. `scene` collects it.
        // So is a surface that wants its render callback run again: a
        // continuous one, or one with a frame requested (#1768).
        if (crate::render_surface::inline_surfaces_dirty(&self.surface_ids)
            || crate::render_surface::surfaces_want_frame(&self.surface_ids))
            && !all_actions.contains(&AppAction::RequestRedraw)
        {
            all_actions.push(AppAction::RequestRedraw);
        }

        // Image loads queued since the last frame (wasm32 runs them here, on
        // this thread, with no document borrowed: a loader may write
        // signals). Their answers are drained by the layout below.
        rinch_dom::image_cache::run_queued_loads();

        // If signals changed, resolve layout
        if self.dirty.swap(false, Ordering::AcqRel) || deferred_ran || self.app.has_dirty_nodes() {
            let (w, h) = self.logical_size();
            let mut repainted = self.app.resolve_and_repaint(w, h);
            // That layout's cascade may have requested background images:
            // run them and lay out once more, so a loader that answers at once
            // is shown in this frame. (Never on native.)
            if rinch_dom::image_cache::run_queued_loads() {
                repainted |= self.app.resolve_and_repaint(w, h);
            }
            if repainted {
                // Deduplicate RequestRedraw
                if !all_actions.contains(&AppAction::RequestRedraw) {
                    all_actions.push(AppAction::RequestRedraw);
                }
            }
        }

        // Process AboutToWait for transitions
        let transition_actions =
            self.app
                .handle_event(PlatformEvent::AboutToWait, self.size, self.scale_factor);
        all_actions.extend(transition_actions);

        all_actions
    }

    /// The last completed performance frame: every [`rinch_dom::perf`]
    /// counter for the previous `update` + `scene`.
    pub fn perf_last_frame(&self) -> rinch_dom::perf::FrameStats {
        self.app.last_frame_perf()
    }

    /// Every performance counter since the context was created or last
    /// [`reset_perf`](Self::reset_perf), the current frame included.
    pub fn perf_total(&self) -> rinch_dom::perf::FrameStats {
        self.app.total_perf()
    }

    /// Zero the performance counters.
    pub fn reset_perf(&mut self) {
        self.app.reset_perf();
    }
}
