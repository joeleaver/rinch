//! The window as the app sees it: its size and surface, the window state it
//! publishes, its props, text scale and device pixel ratio.

use super::*;

impl RinchApp {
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
    pub(super) fn window_facts(&self) -> crate::window::WindowFacts {
        crate::window::WindowFacts {
            scale: Some(self.device_pixel_ratio),
            size: self.window_logical_size,
            physical_size: self.surface_size,
            focused: None,
            safe_area: None,
            keyboard: None,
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
    pub(super) fn publish_window_state_as(&self, doc: u64, state: crate::window::WindowFacts) {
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

    /// Whether the window should have a transparent background.
    pub fn is_transparent(&self) -> bool {
        self.window_props.as_ref().is_some_and(|p| p.transparent)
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
}
