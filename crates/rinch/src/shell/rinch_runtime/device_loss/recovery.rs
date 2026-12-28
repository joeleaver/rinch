//! How many times a device that keeps getting lost is replaced.
//!
//! A rebuild that succeeds says little when the device is lost again at once
//! (a failing driver, a session with no screen): replacing it each time went
//! on for as long as the app ran, several times a second. So a loss soon after
//! the device was published belongs to the recovery of the loss before it: the next
//! device waits longer, and after [`GPU_QUICK_LOSS_LIMIT`] such losses the
//! startup rule decides, as it does for a GPU that never comes back. A device
//! that ran for [`GPU_SETTLED_AFTER`] ends the recovery; losing it later is a
//! first loss again, however many a session has.

use std::cell::Cell;
use std::time::Duration;

use crate::shell::renderer::{OnGpuFailure, Renderer, on_gpu_failure, set_gpu_presenting};

/// How long a device must have run for its loss to be a new one, not the last
/// one's recovery failing. More than a Windows TDR takes to be noticed (2 s
/// by default), so a frame that hangs every new device counts as one recovery.
pub(in crate::shell::rinch_runtime) const GPU_SETTLED_AFTER: Duration = Duration::from_secs(10);
/// How many losses in a row, each within [`GPU_SETTLED_AFTER`] of the device's
/// publish, end the recovery. Windows stops the whole machine when a sixth TDR
/// comes within a minute (`TdrLimitCount`, `TdrLimitTime`).
pub(in crate::shell::rinch_runtime) const GPU_QUICK_LOSS_LIMIT: u32 = 5;
/// The wait before the device after the second loss in a row is made; each
/// later one is twice the last. The first loss's is made at once.
pub(in crate::shell::rinch_runtime) const GPU_QUICK_LOSS_DELAY: Duration =
    Duration::from_millis(500);

/// What follows a loss.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::shell::rinch_runtime) enum AfterLoss {
    /// Make another device, after this wait.
    Replace(Duration),
    /// The startup rule decides.
    GiveUp,
}

/// The device losses in a row, each soon after the device was made.
#[derive(Debug, Default)]
pub(in crate::shell::rinch_runtime) struct QuickLosses(u32);

impl QuickLosses {
    /// A device was lost that had run for `uptime`.
    pub(in crate::shell::rinch_runtime) fn note(&mut self, uptime: Duration) -> AfterLoss {
        if uptime >= GPU_SETTLED_AFTER {
            self.0 = 0;
        }
        self.0 += 1;
        match self.0 {
            1 => AfterLoss::Replace(Duration::ZERO),
            n if n < GPU_QUICK_LOSS_LIMIT => {
                AfterLoss::Replace(GPU_QUICK_LOSS_DELAY * 2u32.pow(n - 2))
            }
            _ => AfterLoss::GiveUp,
        }
    }
}

thread_local! {
    /// Set once rinch gave up on the GPU (the event loop's thread only).
    static GAVE_UP: Cell<bool> = const { Cell::new(false) };
}

/// Whether rinch gave up on a GPU whose device kept getting lost: every window
/// presents with software for the rest of the session, one opened later too.
pub(in crate::shell::rinch_runtime) fn gpu_given_up() -> bool {
    GAVE_UP.with(Cell::get)
}

/// Apply the startup rule to a device that keeps getting lost.
///
/// # Panics
///
/// When the rule allows no fallback: `Renderer::Gpu`, or a device the app
/// configured itself.
pub(in crate::shell::rinch_runtime) fn give_up_on_gpu(choice: Renderer, app_configured_gpu: bool) {
    let why = format!(
        "the GPU device was lost {GPU_QUICK_LOSS_LIMIT} times in a row, each time within \
         {} s of its first use",
        GPU_SETTLED_AFTER.as_secs()
    );
    match on_gpu_failure(choice, app_configured_gpu) {
        OnGpuFailure::FallBack => {
            tracing::error!(
                "rinch: {why}; presenting with the software renderer for the rest of the session"
            );
            GAVE_UP.with(|g| g.set(true));
            // Before any window settles: with only hidden ones to prepare, none
            // starts a renderer that would say so.
            set_gpu_presenting(false);
        }
        OnGpuFailure::Panic => panic!("{why}"),
    }
}
