//! Giving up on a GPU device that keeps getting lost: the startup rule
//! decides, as it does for a GPU that never comes back. When that is, and how
//! long each device before it waits, is `crate::device_recovery`.

use std::cell::Cell;

use crate::device_recovery::gave_up_because;
use crate::shell::renderer::{OnGpuFailure, Renderer, on_gpu_failure, set_gpu_presenting};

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
    let why = gave_up_because();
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
