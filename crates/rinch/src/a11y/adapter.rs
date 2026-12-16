//! The platform adapter. Linux uses `accesskit_unix` (AT-SPI over D-Bus);
//! Windows and macOS get a no-op adapter until theirs are written (the
//! published `accesskit_winit` binds winit 0.30, not rinch's 0.31 fork).
//!
//! The adapter's handlers run on its own thread, so they only set the shared
//! flag and queue events for the window, which the main thread applies.

#[cfg(all(target_os = "linux", not(test)))]
pub(super) use unix::Adapter;

#[cfg(all(not(target_os = "linux"), not(test)))]
pub(super) use noop::Adapter;

#[cfg(test)]
pub(super) use fake::Adapter;

#[cfg(all(target_os = "linux", not(test)))]
mod unix {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use accesskit::{
        ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, TreeUpdate,
    };

    use crate::shell::rinch_runtime::{EventFor, RinchNativeEvent, send_native_event_for};

    /// An assistive technology attached (on the adapter's thread, under the
    /// adapter's lock). The tree is not built here: the main thread owns the
    /// document. Returning `None` leaves the adapter waiting for the first
    /// `update_if_active`, whose update `needs_full` makes the whole tree.
    struct Activation {
        window: u64,
        needs_full: Arc<AtomicBool>,
    }

    impl ActivationHandler for Activation {
        fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
            self.needs_full.store(true, Ordering::Release);
            send_native_event_for(
                EventFor::Window(self.window),
                RinchNativeEvent::A11yActivate,
            );
            None
        }
    }

    /// An action the assistive technology asked for, applied on the main
    /// thread.
    struct Action {
        window: u64,
    }

    impl ActionHandler for Action {
        fn do_action(&mut self, request: ActionRequest) {
            send_native_event_for(
                EventFor::Window(self.window),
                RinchNativeEvent::A11yAction(request),
            );
        }
    }

    /// The assistive technology left.
    struct Deactivation {
        window: u64,
    }

    impl DeactivationHandler for Deactivation {
        fn deactivate_accessibility(&mut self) {
            send_native_event_for(
                EventFor::Window(self.window),
                RinchNativeEvent::A11yDeactivate,
            );
        }
    }

    pub(in crate::a11y) struct Adapter(accesskit_unix::Adapter);

    impl Adapter {
        pub(in crate::a11y) fn new(window: u64, needs_full: Arc<AtomicBool>) -> Self {
            Self(accesskit_unix::Adapter::new(
                Activation { window, needs_full },
                Action { window },
                Deactivation { window },
            ))
        }

        pub(in crate::a11y) fn update_if_active(&mut self, update: impl FnOnce() -> TreeUpdate) {
            self.0.update_if_active(update);
        }

        pub(in crate::a11y) fn set_window_focused(&mut self, focused: bool) {
            self.0.update_window_focus_state(focused);
        }

        pub(in crate::a11y) fn set_root_window_bounds(&mut self, bounds: super::WindowBounds) {
            self.0.set_root_window_bounds(bounds.outer, bounds.inner);
        }
    }
}

#[cfg(all(not(target_os = "linux"), not(test)))]
mod noop {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    use accesskit::TreeUpdate;

    /// No adapter on this platform yet: never activates, so the window's
    /// tree is never built.
    pub(in crate::a11y) struct Adapter;

    impl Adapter {
        pub(in crate::a11y) fn new(_window: u64, _needs_full: Arc<AtomicBool>) -> Self {
            Adapter
        }

        pub(in crate::a11y) fn update_if_active(&mut self, _update: impl FnOnce() -> TreeUpdate) {}

        pub(in crate::a11y) fn set_window_focused(&mut self, _focused: bool) {}

        pub(in crate::a11y) fn set_root_window_bounds(&mut self, _bounds: super::WindowBounds) {}
    }
}

/// The tests' adapter: an assistive technology the test attaches and
/// detaches, keeping every update it was sent.
#[cfg(test)]
mod fake {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use accesskit::TreeUpdate;

    pub(in crate::a11y) struct Adapter {
        needs_full: Arc<AtomicBool>,
        pub(in crate::a11y) active: bool,
        pub(in crate::a11y) sent: Vec<TreeUpdate>,
        /// Re-attach inside the next `update_if_active`, before its closure
        /// runs: an assistive technology that came back between the main
        /// thread's first read of `needs_full` and the adapter's lock.
        pub(in crate::a11y) reattach_in_update: bool,
        /// The last `set_window_focused`, `None` before the first.
        pub(in crate::a11y) window_focused: Option<bool>,
        /// Every `set_root_window_bounds`, in order.
        pub(in crate::a11y) bounds: Vec<super::WindowBounds>,
    }

    impl Adapter {
        pub(in crate::a11y) fn new(_window: u64, needs_full: Arc<AtomicBool>) -> Self {
            Self {
                needs_full,
                active: false,
                sent: Vec::new(),
                reattach_in_update: false,
                window_focused: None,
                bounds: Vec::new(),
            }
        }

        /// What the real adapter's activation does on its thread (the test
        /// then delivers `A11yActivate` itself).
        pub(in crate::a11y) fn attach(&mut self) {
            self.active = true;
            self.needs_full.store(true, Ordering::Release);
        }

        pub(in crate::a11y) fn update_if_active(&mut self, update: impl FnOnce() -> TreeUpdate) {
            if std::mem::take(&mut self.reattach_in_update) {
                self.attach();
            }
            if self.active {
                self.sent.push(update());
            }
        }

        pub(in crate::a11y) fn set_window_focused(&mut self, focused: bool) {
            self.window_focused = Some(focused);
        }

        pub(in crate::a11y) fn set_root_window_bounds(&mut self, bounds: super::WindowBounds) {
            self.bounds.push(bounds);
        }
    }
}

/// Where the window is on the screen, in physical px: `outer` is the whole
/// window with its decorations, `inner` its surface, which AT-SPI's screen
/// coordinates are measured from (`accesskit_unix`'s
/// `Adapter::set_root_window_bounds`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WindowBounds {
    pub(crate) outer: accesskit::Rect,
    pub(crate) inner: accesskit::Rect,
}

impl WindowBounds {
    /// `window`'s bounds, as `accesskit_winit` reads them (winit 0.31's
    /// `surface_position` is relative to the window, so the surface's
    /// screen origin is the outer position plus it). Where the screen
    /// position cannot be known, both origins are zero and only the sizes
    /// are real, as `accesskit_winit` sends them there: screen coordinates
    /// then equal window coordinates, and the root still has its size. That
    /// is a Wayland toplevel or layer surface (`outer_position` is
    /// unsupported there) and a popup, whose position is relative to its
    /// parent (rinch makes popups only on Wayland, where the parent's
    /// position is unknown too).
    pub(crate) fn of(window: &dyn winit::window::Window) -> Self {
        let rect = |(x, y): (i32, i32), size: winit::dpi::PhysicalSize<u32>| {
            accesskit::Rect::from_origin_size(
                (f64::from(x), f64::from(y)),
                (f64::from(size.width), f64::from(size.height)),
            )
        };
        let popup = window.window_type() == winit::window::WindowType::Popup;
        let (outer, inner) = match window.outer_position() {
            Ok(outer) if !popup => {
                let surface = window.surface_position();
                (
                    (outer.x, outer.y),
                    (outer.x + surface.x, outer.y + surface.y),
                )
            }
            _ => ((0, 0), (0, 0)),
        };
        Self {
            outer: rect(outer, window.outer_size()),
            inner: rect(inner, window.surface_size()),
        }
    }
}
