//! Replacing the page's WebGPU device after a loss: by the desktop's rule
//! (`crate::device_recovery`), so that a device that keeps getting lost is not
//! requested for ever (#3886).
//!
//! A device to be waited for is requested by the first surface that asks for
//! a frame once the wait is over ([`device_for_frame`](super::device_for_frame)),
//! and it is a surface's asking that sets the timer. So with no surface left
//! nothing is requested, and [`surfaces_gone`] takes the timer back. A surface
//! worker without a canvas is the same. Neither wants a replacement at once
//! either (#3986): one is then a wait already over, requested when a surface or
//! the canvas is back.

use std::time::Duration;

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_time::Instant;
use wgpu::DeviceLostReason;

use super::{Phase, STATE, request_device, wake_gpu_surfaces, wanted_at_once};
use crate::device_recovery::{AfterLoss, gave_up_because};
use crate::web_runtime::global::{clear_timeout, set_timeout};

/// What to do about a loss, once the state is not borrowed.
enum Next {
    Request,
    /// The surfaces ask again: to wait, or to draw with their render callback.
    Wake,
    Nothing,
}

/// On the loss of the device rinch made as `generation`, replace it, at once
/// or after a wait, or report none: when it was destroyed on purpose, or keeps
/// getting lost. A loss reported for a device that is no longer the current
/// one changes nothing.
pub(super) fn watch_for_loss(device: &wgpu::Device, generation: u64) {
    let ready_at = Instant::now();
    device.set_device_lost_callback(move |reason, message| {
        match STATE.with(|s| {
            let mut s = s.borrow_mut();
            let current = matches!(s.phase, Phase::Ready(_)) && s.generation == generation;
            if !current || s.external {
                return Next::Nothing;
            }
            if reason == DeviceLostReason::Destroyed {
                tracing::warn!(
                    "the WebGPU device of RenderSurface GPU frames was destroyed; surfaces draw \
                     with their render callback from now on"
                );
                s.phase = Phase::Unavailable;
                return Next::Wake;
            }
            match s.losses.note(ready_at.elapsed()) {
                AfterLoss::Replace(Duration::ZERO) if wanted_at_once() => {
                    tracing::warn!("the WebGPU device was lost ({message}); requesting a new one");
                    s.phase = Phase::Pending;
                    Next::Request
                }
                AfterLoss::Replace(wait) => {
                    if wait.is_zero() {
                        tracing::warn!(
                            "the WebGPU device was lost ({message}); requesting a new one when \
                             there is a canvas to draw again"
                        );
                    } else {
                        tracing::warn!(
                            "the WebGPU device was lost ({message}); requesting a new one in \
                             {wait:?}"
                        );
                    }
                    s.phase = Phase::Waiting(Instant::now() + wait);
                    Next::Wake
                }
                AfterLoss::GiveUp => {
                    tracing::error!(
                        "{} ({message}); surfaces draw with their render callback from now on",
                        gave_up_because()
                    );
                    s.phase = Phase::Unavailable;
                    Next::Wake
                }
            }
        }) {
            Next::Request => request_device(),
            Next::Wake => wake_gpu_surfaces(),
            Next::Nothing => {}
        }
    });
}

/// The timer that wakes the surfaces at the end of a wait; dropped, it does
/// not fire.
pub(super) struct WaitTimer(i32);

impl WaitTimer {
    /// `None` where the scope has no timers: then nothing is waited for.
    pub(super) fn set(wait: Duration) -> Option<Self> {
        // Rounded up: a surface asking before its time would wait again.
        let ms = wait.as_millis() as i32 + 1;
        ON_WAIT_OVER
            .with(|f| set_timeout(f.as_ref().unchecked_ref(), ms))
            .ok()
            .map(Self)
    }
}

impl Drop for WaitTimer {
    fn drop(&mut self) {
        clear_timeout(self.0);
    }
}

thread_local! {
    static ON_WAIT_OVER: Closure<dyn Fn()> = Closure::new(|| {
        STATE.with(|s| s.borrow_mut().timer = None);
        wake_gpu_surfaces();
    });
}

/// The last surface with a GPU render callback was unmounted, or a surface
/// worker's canvas is gone: nothing waits any more. One mounted later goes on
/// with what is left of the wait.
pub(crate) fn surfaces_gone() {
    STATE.with(|s| s.borrow_mut().timer = None);
}
