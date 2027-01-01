//! Whether a frame is owed: the checks the frame clocks and the paint
//! preamble ask before skipping a frame.

use super::*;

impl RinchApp {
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
            || self.color_scheme_owed()
            || self.keyboard_owed()
    }

    /// Whether the on-screen keyboard or the field above it moved since the
    /// last layout (`app/keyboard_inset.rs`): neither dirties a node.
    pub(super) fn keyboard_owed(&self) -> bool {
        #[cfg(any(feature = "windowing", test))]
        return self.keyboard_follow_owed();
        #[cfg(not(any(feature = "windowing", test)))]
        false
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
    pub(super) fn has_owed_scroll(d: &RinchDocument) -> bool {
        !d.tree.scroll.scroll_into_view_requests.is_empty()
            || !d.tree.scroll.scroll_to_fraction_requests.is_empty()
            // A gesture's snap that rested with nothing left to move (#3694).
            || !d.tree.scroll.snap_events.is_empty()
            // A smooth scroll waits for the layout it glides in (#3928).
            || (!d.tree.scroll.smooth_scroll_requests.is_empty() && d.layout_pending())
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
    pub(super) fn has_owed_editor_overlay_pass(&self) -> bool {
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
            || self.color_scheme_owed()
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
}
