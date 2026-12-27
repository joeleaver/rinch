//! Whether a tray's icon has somewhere to be shown, told on every change
//! (issue #3114).

#[cfg(freedesktop)]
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
    /// What writes the signal. Stopped before the signal goes. (On Windows the
    /// event thread's tray holds it, and goes first: `native`.)
    #[cfg(freedesktop)]
    _watch: Option<linux::Watch>,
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
            #[cfg(freedesktop)]
            _watch: None,
            _scope: scope,
        }
    }

    /// What `watch` reads, now and from now on.
    #[cfg(freedesktop)]
    pub(super) fn watched(watch: linux::Watch) -> Self {
        let mut this = Self::fixed(false);
        let signal = this.signal;
        signal.set(watch.tell(move |available| signal.send(available)));
        this._watch = Some(watch);
        this
    }

    /// What the event thread tells when the icon comes and goes. The signal is
    /// written on the interface thread, from its queue, for as long as this
    /// lives.
    #[cfg(not(freedesktop))]
    pub(super) fn teller(&self) -> Box<dyn Fn(bool) + Send> {
        let signal = self.signal;
        Box::new(move |available| {
            // Queued: a window procedure can be called from anywhere the
            // event thread pumps messages.
            crate::shell::rinch_runtime::run_on_main_thread(move || {
                if signal.is_alive() {
                    signal.set_if_changed(available);
                }
            });
        })
    }

    pub(super) fn get(&self) -> bool {
        self.signal.get()
    }
}
