//! Whether a tray's icon has somewhere to be shown, told on every change
//! (issue #3114).

#[cfg(target_os = "linux")]
pub(super) mod linux;
#[cfg(target_os = "windows")]
pub(super) mod windows;

use rinch_core::{Scope, Signal};

/// A tray's availability: the signal [`TrayIcon::available`] reads, and what
/// keeps it true.
///
/// [`TrayIcon::available`]: super::TrayIcon::available
pub(super) struct Availability {
    signal: Signal<bool>,
    /// What writes the signal. Stopped before the signal goes.
    #[cfg(target_os = "linux")]
    _watch: Option<linux::Watch>,
    #[cfg(target_os = "windows")]
    _watch: Option<windows::Watch>,
    /// Owns `signal`, which lives as long as the tray and not as long as the
    /// component that built it.
    _scope: Scope,
}

impl Availability {
    /// An availability nothing watches.
    pub(super) fn fixed(available: bool) -> Self {
        let scope = Scope::new();
        let signal = scope.run(|| Signal::new(available));
        Self {
            signal,
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            _watch: None,
            _scope: scope,
        }
    }

    /// What `watch` reads, now and from now on.
    #[cfg(target_os = "linux")]
    pub(super) fn watched(watch: linux::Watch) -> Self {
        let mut this = Self::fixed(false);
        let signal = this.signal;
        signal.set(watch.tell(move |available| signal.send(available)));
        this._watch = Some(watch);
        this
    }

    /// The icon of `tray`, which has just been added.
    #[cfg(target_os = "windows")]
    pub(super) fn watched(
        tray: tray_icon::TrayIcon,
        tooltip: std::rc::Rc<std::cell::RefCell<Option<String>>>,
    ) -> Self {
        let mut this = Self::fixed(true);
        let signal = this.signal;
        this._watch = windows::Watch::start(tray, tooltip, move |available| {
            // Queued: a window procedure can be called from anywhere the
            // main thread pumps messages.
            crate::shell::rinch_runtime::run_on_main_thread(move || {
                if signal.is_alive() {
                    signal.set_if_changed(available);
                }
            });
        });
        this
    }

    pub(super) fn get(&self) -> bool {
        self.signal.get()
    }
}
