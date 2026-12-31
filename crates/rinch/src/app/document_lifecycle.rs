//! A document's life in a `RinchApp`: mounting the root component, the key
//! its registries use, and disposing of it.

use super::*;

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

impl RinchApp {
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
        // Every paint of this app reports its frame (`note_frame`), so code of
        // the document can wait for one (#4011).
        rinch_core::frame_notify::report_frames(doc.borrow().doc_key());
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
            d.clear_dirty_nodes();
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

        // The layout above left nothing dirty, so a frame with nothing else to
        // do lays out nothing and would publish no bounds: a reader of a
        // `bounds_signal` would keep the zero rect until something changed
        // (#4009). Published here, and what the readers write is laid out.
        if !rinch_core::reactive::registered_bounds_nodes(self.doc_key()).is_empty() {
            self.refresh_bounds_signals();
            // A scroll asked for while mounting waits for the first frame,
            // which has the size the window got (#4011): settling here would
            // spend it on the size the window asked for.
            let (into_view, to_fraction) = {
                let mut d = doc.borrow_mut();
                (
                    d.drain_scroll_into_view_requests(),
                    d.drain_scroll_to_fraction_requests(),
                )
            };
            self.settle_bounds_writes(viewport_width, viewport_height);
            let mut d = doc.borrow_mut();
            for node in into_view {
                d.request_scroll_into_view(node);
            }
            for (node, fraction, margin) in to_fraction {
                d.request_scroll_to_fraction(node, fraction, margin);
            }
        }
    }

    /// A frame of this document has been painted.
    pub(crate) fn note_frame(&self) {
        rinch_core::frame_notify::note_frame(self.doc_key());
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
}
