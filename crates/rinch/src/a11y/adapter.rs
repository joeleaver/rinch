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
    }

    impl Adapter {
        pub(in crate::a11y) fn new(_window: u64, needs_full: Arc<AtomicBool>) -> Self {
            Self {
                needs_full,
                active: false,
                sent: Vec::new(),
                reattach_in_update: false,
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

        pub(in crate::a11y) fn set_window_focused(&mut self, _focused: bool) {}
    }
}
