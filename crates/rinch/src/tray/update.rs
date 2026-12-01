//! Runtime changes on their way to the ksni service, off the main thread (Linux).

use super::item::RinchKsniTray;
use super::menu::KsniMenuEntry;
use std::sync::Arc;

/// The changes waiting for the Linux update thread, coalesced: each field holds
/// only the newest value asked for.
#[derive(Default)]
pub(super) struct KsniPending {
    pub(super) icon: Option<Vec<ksni_icon::Icon>>,
    pub(super) tooltip: Option<String>,
    pub(super) menu: Option<Vec<KsniMenuEntry>>,
    /// The newest state of each check mark that changed, by entry key.
    pub(super) checks: std::collections::HashMap<u64, bool>,
}

/// `ksni::Icon` on Linux; a stand-in elsewhere so the coalescing logic (which
/// has no platform in it) compiles and is tested on every host.
pub(super) mod ksni_icon {
    pub(super) use ksni::Icon;
    #[cfg(not(target_os = "linux"))]
    #[allow(dead_code)]
    pub(super) struct Icon;
}
impl KsniPending {
    pub(super) fn is_empty(&self) -> bool {
        self.icon.is_none()
            && self.tooltip.is_none()
            && self.menu.is_none()
            && self.checks.is_empty()
    }

    /// Apply these changes to the tray the service serves.
    pub(super) fn apply(self, tray: &mut RinchKsniTray) {
        if let Some(icon) = self.icon {
            tray.icon_pixmap = icon;
        }
        if let Some(tooltip) = self.tooltip {
            tray.tooltip = tooltip;
        }
        if let Some(menu) = self.menu {
            tray.menu_entries = menu;
        }
        if !self.checks.is_empty() {
            set_checks(&mut tray.menu_entries, &self.checks);
        }
    }
}
/// Set each toggle entry named in `checks` to its state there.
pub(super) fn set_checks(
    entries: &mut [KsniMenuEntry],
    checks: &std::collections::HashMap<u64, bool>,
) {
    for entry in entries {
        match entry {
            KsniMenuEntry::Item {
                toggle: Some(toggle),
                ..
            } => {
                if let Some(&on) = checks.get(&toggle.key) {
                    toggle.checked = on;
                }
            }
            KsniMenuEntry::Submenu { entries, .. } => set_checks(entries, checks),
            _ => {}
        }
    }
}
/// The thread that carries runtime changes to a Linux tray's ksni service.
///
/// [`push`](Self::push) merges a change into the pending set and wakes the
/// thread; it never waits for the service. The thread takes the whole set and
/// applies it in one `Handle::update`, which blocks *that* thread until the
/// service has emitted its change signals — a hung StatusNotifierWatcher holds
/// it there, and every change made meanwhile is merged into the next set
/// rather than queued. So the caller never blocks, and memory held behind a
/// hung watcher is one set of changes, not one per call.
pub(super) struct KsniUpdater {
    pub(super) shared: Arc<KsniUpdaterShared>,
}
#[derive(Default)]
pub(super) struct KsniUpdaterShared {
    pub(super) state: std::sync::Mutex<(KsniPending, bool)>,
    pub(super) wake: std::sync::Condvar,
}
impl KsniUpdater {
    /// Start the thread, which hands each set of changes to `sink`.
    pub(super) fn spawn(
        mut sink: impl FnMut(KsniPending) + Send + 'static,
    ) -> std::io::Result<Self> {
        let shared = Arc::new(KsniUpdaterShared::default());
        let theirs = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("rinch-tray-update".into())
            .spawn(move || {
                loop {
                    let pending = {
                        let mut state = theirs.state.lock().unwrap_or_else(|p| p.into_inner());
                        while state.0.is_empty() && !state.1 {
                            state = theirs.wake.wait(state).unwrap_or_else(|p| p.into_inner());
                        }
                        if state.1 {
                            return;
                        }
                        std::mem::take(&mut state.0)
                    };
                    sink(pending);
                }
            })?;
        Ok(Self { shared })
    }

    /// Merge a change into the pending set and wake the thread.
    pub(super) fn push(&self, change: impl FnOnce(&mut KsniPending)) {
        let mut state = self.shared.state.lock().unwrap_or_else(|p| p.into_inner());
        if state.1 {
            return;
        }
        change(&mut state.0);
        drop(state);
        self.shared.wake.notify_one();
    }

    /// Stop the thread once it is done with the set it holds; what is still
    /// pending is dropped.
    pub(super) fn close(&self) {
        let mut state = self.shared.state.lock().unwrap_or_else(|p| p.into_inner());
        state.1 = true;
        state.0 = KsniPending::default();
        drop(state);
        self.shared.wake.notify_one();
    }
}

impl Drop for KsniUpdater {
    fn drop(&mut self) {
        self.close();
    }
}
