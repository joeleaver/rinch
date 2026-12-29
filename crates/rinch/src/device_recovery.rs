//! How many times a GPU device that keeps getting lost is replaced: the rule
//! the desktop shell, the Android shell and the browser's WebGPU device share.
//!
//! A replacement that succeeds says little when the device is lost again at
//! once (a failing driver, a session with no screen): replacing it each time
//! would go on for as long as the app runs, several times a second. So a loss
//! soon after the device was first used belongs to the recovery of the loss
//! before it: the next device waits longer, and after
//! [`GPU_QUICK_LOSS_LIMIT`] such losses there is no other. A device that ran
//! for [`GPU_SETTLED_AFTER`] ends the recovery; losing it later is a first
//! loss again, however many a session has.
//!
//! The shells' tries for one replacement are bounded here too: a device can be
//! slow to come back.

use std::time::Duration;

/// How long a device must have run for its loss to be a new one, not the last
/// one's recovery failing. More than a Windows TDR takes to be noticed (2 s
/// by default), so a frame that hangs every new device counts as one recovery.
pub(crate) const GPU_SETTLED_AFTER: Duration = Duration::from_secs(10);
/// How many losses in a row, each within [`GPU_SETTLED_AFTER`] of the device's
/// first use, end the recovery. Windows stops the whole machine when a sixth
/// TDR comes within a minute (`TdrLimitCount`, `TdrLimitTime`).
pub(crate) const GPU_QUICK_LOSS_LIMIT: u32 = 5;
/// The wait before the device after the second loss in a row is made; each
/// later one is twice the last. The first loss's is made at once.
pub(crate) const GPU_QUICK_LOSS_DELAY: Duration = Duration::from_millis(500);

/// How long the tries for a replacement go on after a loss: a TDR or a driver
/// reset can take a few seconds before a new device can be made. What then: on
/// the desktop the startup rule (a fallback to software, or a panic), on
/// Android no more frames until the next window.
#[cfg(not(web_gpu))]
pub(crate) const GPU_REBUILD_LIMIT: Duration = Duration::from_secs(5);
/// The wait before the second try; each later wait is twice the last, up to
/// [`GPU_REBUILD_MAX_DELAY`], and never past the limit.
#[cfg(not(web_gpu))]
pub(crate) const GPU_REBUILD_FIRST_DELAY: Duration = Duration::from_millis(100);
#[cfg(not(web_gpu))]
pub(crate) const GPU_REBUILD_MAX_DELAY: Duration = Duration::from_secs(1);

/// What follows a loss.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum AfterLoss {
    /// Make another device, after this wait.
    Replace(Duration),
    /// Make no other.
    GiveUp,
}

/// The device losses in a row, each soon after the device was made.
#[derive(Debug, Default)]
pub(crate) struct QuickLosses(u32);

impl QuickLosses {
    /// `Default`, for a `const` thread-local.
    #[cfg(web_gpu)]
    pub(crate) const fn new() -> Self {
        Self(0)
    }

    /// A device was lost that had run for `uptime`.
    pub(crate) fn note(&mut self, uptime: Duration) -> AfterLoss {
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

/// Why there is no other device after [`AfterLoss::GiveUp`], for the log.
pub(crate) fn gave_up_because() -> String {
    format!(
        "the GPU device was lost {GPU_QUICK_LOSS_LIMIT} times in a row, each time within {} s \
         of its first use",
        GPU_SETTLED_AFTER.as_secs()
    )
}
