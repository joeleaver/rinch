//! A window's size: what `set_current_window_size` asks, and the minimum and
//! maximum (`WindowProps::min_size` / `max_size`, issue #3296) every size
//! the shell gives a window is kept inside.
//!
//! The limits are CSS px in the props and the display's logical px in winit
//! ([`ShellWindow::size_limits`] converts at the app's zoom). They reach the
//! window manager through winit (the window's attributes, and its setters
//! when they change or the zoom does), and rinch holds them itself wherever
//! it sizes the window: a layer surface's resize gesture (`Gesture::within`),
//! [`RinchRuntime::request_window_size`], the size a hidden window is shown
//! at (`main_window_attributes`) and prepared at (`hidden_size`).

use super::*;
use crate::size_limits::{SizeLimit, SizeLimits};

impl ShellWindow {
    /// The window's limits in its document's CSS px, as its props ask.
    pub(super) fn css_size_limits(&self) -> SizeLimits {
        self.app
            .window_props
            .as_ref()
            .map_or_else(SizeLimits::default, SizeLimits::of)
    }

    /// The window's limits in the display's logical px (winit's), at the
    /// app's zoom now.
    pub(super) fn size_limits(&self) -> SizeLimits {
        self.css_size_limits().zoomed(crate::zoom::current())
    }

    /// Whether the person may resize the window (`WindowProps::resizable`;
    /// a window without props is). The window manager is given the limits
    /// only then: winit holds a window that is not resizable at its size by
    /// giving it that size as its minimum and maximum, which the limits
    /// would replace. rinch's own sizing still keeps it inside them.
    pub(super) fn resizable(&self) -> bool {
        self.app.window_props.as_ref().is_none_or(|p| p.resizable)
    }

    /// Log the warning for a limit in the props that is ignored
    /// ([`SizeLimits::invalid_in`]).
    pub(super) fn warn_ignored_size_limits(&self) {
        if let Some(warning) = self
            .app
            .window_props
            .as_ref()
            .and_then(SizeLimits::invalid_in)
        {
            tracing::warn!("{warning}");
        }
    }

    /// The size the live window is to be asked for so that it is inside its
    /// limits, logical; `None` when it is (to half a pixel, the rounding
    /// of a fractional scale), maximized or fullscreen (the platform's
    /// size then), or there is no window.
    fn size_outside_limits(&self, limits: SizeLimits) -> Option<(f64, f64)> {
        let w = self.window.as_ref()?;
        let raw = w.raw();
        if raw.is_maximized() || raw.fullscreen().is_some() {
            return None;
        }
        let size = raw.surface_size().to_logical::<f64>(w.os_scale_factor());
        let current = (size.width, size.height);
        let wanted = limits.clamp(current);
        let off = (wanted.0 - current.0).abs() >= 0.5 || (wanted.1 - current.1).abs() >= 0.5;
        off.then_some(wanted)
    }
}

impl ShellWindow {
    /// The window-free half of [`RinchRuntime::request_window_size`]: ask
    /// for `width` x `height` logical px, kept inside the window's limits.
    /// A live layer surface stages it for the turn's commit (#2464); a
    /// toplevel asks winit, and the physical size it answers with when it
    /// resized at once (winit sends no `SurfaceResized` for that) is for
    /// the caller to hand to the window's resize path; a hidden window
    /// keeps it for its show.
    pub(super) fn ask_window_size(
        &mut self,
        width: f64,
        height: f64,
    ) -> Option<winit::dpi::PhysicalSize<u32>> {
        let (width, height) = self.size_limits().clamp((width, height));
        let size = Size::Logical(LogicalSize::new(width, height));
        if self.window.is_some() && self.stage_layer_size(size) {
            return None;
        }
        match &self.window {
            Some(w) => w.raw().request_surface_size(size),
            None => {
                self.saved_geometry.size = Some(size);
                window_geometry::publish_hidden(self.facts_key, None, Some((width, height)));
                None
            }
        }
    }

    /// The window-free half of [`RinchRuntime::enforce_size_limits`]: give
    /// the live window its limits at the zoom now, and answer the size to
    /// ask it for when it is outside them. Nothing for a hidden window,
    /// which takes them when it is made again.
    pub(super) fn apply_size_limits(&self) -> Option<(f64, f64)> {
        let limits = self.size_limits();
        let window = self.window.as_ref()?;
        if self.resizable() {
            // `None`s clear what an earlier call set.
            limits.apply_to_window(window.raw());
        }
        self.size_outside_limits(limits)
    }
}

impl RinchRuntime {
    /// `set_current_window_size` / `WindowHandle::set_size`: resize `role`'s
    /// window to `width` x `height` logical px, kept inside its limits
    /// ([`ShellWindow::ask_window_size`]).
    pub(super) fn request_window_size(
        &mut self,
        role: WindowRole,
        width: f64,
        height: f64,
        event_loop: &dyn ActiveEventLoop,
    ) {
        if let Some(physical) = self.w(role).ask_window_size(width, height) {
            // Resized at once: the window's own path (renderer, layout,
            // publish).
            self.window_event_for(role, event_loop, WindowEvent::SurfaceResized(physical));
        }
    }

    /// `set_current_window_min_size` / `set_current_window_max_size` (and
    /// `WindowHandle`'s): the props take the new limit (so a window made
    /// again by a show has it), and the window is held to it now
    /// ([`Self::enforce_size_limits`]).
    pub(super) fn set_window_size_limit(
        &mut self,
        role: WindowRole,
        which: SizeLimit,
        value: Option<(f64, f64)>,
        event_loop: &dyn ActiveEventLoop,
    ) {
        let w = self.w(role);
        which.store(
            w.app.window_props.get_or_insert_with(Default::default),
            value,
        );
        w.warn_ignored_size_limits();
        self.enforce_size_limits(role, event_loop);
    }

    /// Give `role`'s window its limits at the zoom now, and bring its size
    /// inside them ([`ShellWindow::apply_size_limits`]): after a limit
    /// changes, and after the zoom does (a minimum in CSS px is more of the
    /// display at a larger zoom).
    pub(super) fn enforce_size_limits(
        &mut self,
        role: WindowRole,
        event_loop: &dyn ActiveEventLoop,
    ) {
        if let Some((width, height)) = self.w(role).apply_size_limits() {
            self.request_window_size(role, width, height, event_loop);
        }
    }
}

#[cfg(test)]
#[path = "size_limits_tests.rs"]
mod tests;
