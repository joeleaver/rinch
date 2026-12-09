//! Telling a stream's owner that its device went away (unplugged, or the
//! audio server dropped it).
//!
//! The backend's error callback runs on its own audio thread, before the
//! owner may have asked to be told, so the signal remembers that it fired:
//! a callback installed afterwards runs at once.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

type LostCallback = Box<dyn FnMut() + Send>;

/// Fired once when a stream's device disappears.
#[derive(Default)]
pub(crate) struct DeviceLost {
    lost: AtomicBool,
    cb: Mutex<Option<LostCallback>>,
}

impl DeviceLost {
    /// The device is gone. Runs the callback, if one is installed, on the
    /// calling (audio) thread; later calls do nothing.
    #[cfg_attr(
        not(all(not(target_arch = "wasm32"), feature = "audio")),
        allow(dead_code)
    )]
    pub(crate) fn fire(&self) {
        if self.lost.swap(true, Ordering::AcqRel) {
            return;
        }
        let cb = self.cb.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(mut cb) = cb {
            cb();
        }
    }

    pub(crate) fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Acquire)
    }

    /// Run `cb` when the device goes, or now if it has gone already.
    pub(crate) fn on_lost(&self, mut cb: LostCallback) {
        let mut slot = self.cb.lock().unwrap_or_else(|e| e.into_inner());
        // Checked under the lock: `fire` sets the flag before it takes the
        // slot, so a callback stored here after that is run here instead.
        if self.lost.load(Ordering::Acquire) {
            drop(slot);
            cb();
        } else {
            *slot = Some(cb);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicU32;

    #[test]
    fn a_callback_installed_before_the_loss_runs_once() {
        let d = DeviceLost::default();
        let n = Arc::new(AtomicU32::new(0));
        let n2 = n.clone();
        d.on_lost(Box::new(move || {
            n2.fetch_add(1, Ordering::SeqCst);
        }));
        assert!(!d.is_lost());
        d.fire();
        d.fire();
        assert!(d.is_lost());
        assert_eq!(n.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_callback_installed_after_the_loss_runs_at_once() {
        let d = DeviceLost::default();
        d.fire();
        let n = Arc::new(AtomicU32::new(0));
        let n2 = n.clone();
        d.on_lost(Box::new(move || {
            n2.fetch_add(1, Ordering::SeqCst);
        }));
        assert_eq!(n.load(Ordering::SeqCst), 1);
    }
}
