//! The devices of an app that owns its GPU stack
//! ([`App::external_gpu`](crate::App::external_gpu)): which one rinch presents
//! with next, and which of them the app reported lost.

use std::sync::{Arc, Weak};

use wgpu::Device;

use super::{Due, GPU, GpuSlot};
use crate::device_life::DeviceLife;
use crate::shell::desktop::{ExternalGpu, configured_external_gpu};

/// What rinch knows of the app's devices.
pub(super) struct External {
    /// The one it handed over to replace its first one.
    replacement: Option<ExternalGpu>,
    /// The life of every device rinch was handed or heard the loss of, and
    /// that something still holds.
    ///
    /// A device is told by its `Arc`, never by `Device`'s `==`: that compares
    /// ids each `wgpu::Instance` counts for itself, so the first devices of
    /// two instances are equal. The `Weak` keeps the address from being used
    /// again while it is listed.
    lives: Vec<KnownDevice>,
}

struct KnownDevice {
    device: Weak<Device>,
    life: DeviceLife,
    /// Its own reporter said it is lost: it stays so, even handed over again.
    /// A loss [`note_external_gpu_lost`] laid on it may be another device's.
    reported: bool,
}

impl External {
    #[cfg(test)]
    pub(super) fn known_devices(&self) -> usize {
        self.lives.len()
    }

    pub(super) const fn new() -> Self {
        Self {
            replacement: None,
            lives: Vec::new(),
        }
    }

    /// `device`, the same entry each time it is asked for.
    fn known(&mut self, device: &Weak<Device>) -> &mut KnownDevice {
        let at = self.lives.iter().position(|k| k.device.ptr_eq(device));
        let at = at.unwrap_or_else(|| {
            self.lives.retain(|k| k.device.strong_count() > 0);
            self.lives.push(KnownDevice {
                device: device.clone(),
                life: DeviceLife::default(),
                reported: false,
            });
            self.lives.len() - 1
        });
        &mut self.lives[at]
    }
}

impl GpuSlot {
    fn external(&self) -> std::sync::MutexGuard<'_, External> {
        self.external.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The app's `device` is lost, as the app says
    /// ([`ExternalGpuLossReporter::report_lost`]): nothing more is drawn on
    /// it, whether it is published, waits to be, or is handed over only later.
    /// No other device is touched. Not due: the replacement comes when the
    /// app hands one over.
    pub(crate) fn external_lost(&self, device: &Weak<Device>) {
        let mut external = self.external();
        let known = external.known(device);
        known.reported = true;
        known.life.note_lost();
    }

    /// The app says that "the" device is lost, naming none
    /// ([`note_external_gpu_lost`]): the published one is meant; with none
    /// published (every window hidden, or none made yet), the `configured`
    /// one. A replacement not published yet is left alone: the loss may be its
    /// predecessor's, reported late.
    pub(crate) fn note_external_lost(&self, configured: &ExternalGpu) {
        if let Some(handle) = self.handle() {
            handle.life.note_lost();
            return;
        }
        let mut external = self.external();
        if external.replacement.is_none() {
            external
                .known(&Arc::downgrade(&configured.device))
                .life
                .note_lost();
        }
    }

    /// The app's replacement for the device it gave
    /// [`App::external_gpu`](crate::App::external_gpu).
    pub(crate) fn replace_external(&self, gpu: ExternalGpu) {
        let old = {
            let mut external = self.external();
            // Handed over again, a device the deprecated call took for lost is
            // alive after all. One that is alive keeps its life, which the
            // windows on it share.
            let device = Arc::downgrade(&gpu.device);
            external
                .lives
                .retain(|k| k.reported || !k.life.is_lost() || !k.device.ptr_eq(&device));
            external.replacement.replace(gpu)
        };
        // Once the lock is released: dropping a device's last queue can run
        // the app's device-lost callback, which takes the lock.
        drop(old);
        self.mark_due(Due::Handover);
    }

    /// The app's device a new window presents with: its replacement, when it
    /// handed one over, else the one it configured; and its life.
    pub(crate) fn external_source(&self, configured: &ExternalGpu) -> (ExternalGpu, DeviceLife) {
        let mut external = self.external();
        let gpu = external.replacement.as_ref().unwrap_or(configured).clone();
        let life = external.known(&Arc::downgrade(&gpu.device)).life.clone();
        (gpu, life)
    }
}

// ── Public API ───────────────────────────────────────────────────────────────

/// Tells rinch that one device of an app that owns its GPU stack was lost.
/// Made by [`ExternalGpu::loss_reporter`], for that stack's device.
///
/// Clones report the same device. It does not keep the device alive, so the
/// device's own lost callback can hold it.
#[derive(Clone, Debug)]
pub struct ExternalGpuLossReporter {
    pub(super) device: Weak<Device>,
}

impl ExternalGpuLossReporter {
    /// The device was lost: call it from the app's own
    /// `Device::set_device_lost_callback`, on any thread. rinch then draws
    /// and presents nothing on that device, as after a loss of its own, until
    /// the app hands over a replacement with [`replace_external_gpu`].
    ///
    /// It speaks of its own device only, so it can be called at any time: for
    /// a device already replaced (one that reports its loss late, or that the
    /// app destroys after the move) it changes nothing for the successor, and
    /// a loss before the device is handed to rinch, or before rinch takes it
    /// up, is remembered.
    ///
    /// Until the replacement every call on the lost device fails, and wgpu's
    /// default error handler panics on a validation error from a resource the
    /// loss made invalid: the app installs an `on_uncaptured_error` handler on
    /// its device that drops those, as rinch does on its own device.
    pub fn report_lost(&self) {
        tracing::warn!(
            "rinch: the app reported the loss of a GPU device; nothing more is drawn on it"
        );
        GPU.external_lost(&self.device);
    }
}

impl ExternalGpu {
    /// What tells rinch of the loss of this stack's device (#1788). rinch does
    /// not watch an app's own device: wgpu keeps one device-lost callback per
    /// device, and rinch's would replace the app's. Make the reporter before
    /// handing the stack to [`App::external_gpu`](crate::App::external_gpu) or
    /// [`replace_external_gpu`], and call it from the app's callback:
    ///
    /// ```no_run
    /// # fn hand_over(gpu: rinch::prelude::ExternalGpu) {
    /// let loss = gpu.loss_reporter();
    /// gpu.device.set_device_lost_callback(move |_reason, _message| {
    ///     loss.report_lost();
    ///     // make a new stack, then call replace_external_gpu
    /// });
    /// # }
    /// ```
    ///
    /// The device is told by the `Arc` in [`ExternalGpu::device`]: hand rinch
    /// this stack or a clone of it, not one with the device in a new `Arc`.
    pub fn loss_reporter(&self) -> ExternalGpuLossReporter {
        ExternalGpuLossReporter {
            device: Arc::downgrade(&self.device),
        }
    }
}

/// Hand rinch a new device to replace the one given
/// [`App::external_gpu`](crate::App::external_gpu), from any thread (#1788).
///
/// rinch does not watch an app's own device for its loss: wgpu keeps one
/// device-lost callback per device, and rinch's would replace the app's. The
/// app watches it (`Device::set_device_lost_callback`), calls
/// [`ExternalGpuLossReporter::report_lost`] from that callback, makes a new
/// stack, and calls this. At the event loop's next turn rinch rebuilds every
/// window on `gpu` (the adapter must be able to present to them, or that
/// panics as at startup), drops the surfaces' GPU targets and registered
/// textures, and calls the [`on_gpu_device_replaced`](super::on_gpu_device_replaced)
/// listeners. It also serves to move the app to another GPU with no loss at
/// all.
///
/// Ignored, with a warning, in an app that did not start with
/// `App::external_gpu`: rinch owns that device and replaces it itself.
pub fn replace_external_gpu(gpu: ExternalGpu) {
    if configured_external_gpu().is_none() {
        tracing::warn!(
            "rinch: replace_external_gpu ignored: the app did not start with App::external_gpu, \
             and rinch replaces its own device itself"
        );
        return;
    }
    GPU.replace_external(gpu);
}

/// Tell rinch that the device it draws on now, given
/// [`App::external_gpu`](crate::App::external_gpu) or [`replace_external_gpu`],
/// was lost, from any thread (#1788).
///
/// It names no device, so rinch has to guess. Called for a device already
/// replaced, it takes the successor for lost, and the windows stay blank until
/// another replacement; called for a replacement rinch has not taken up yet,
/// it is ignored. [`ExternalGpu::loss_reporter`] names the device and has
/// neither fault.
///
/// Ignored in an app that did not start with `App::external_gpu`: rinch
/// watches its own device itself.
#[deprecated(
    note = "names no device, so a late report takes the replacement for lost; \
            use `ExternalGpu::loss_reporter`"
)]
pub fn note_external_gpu_lost() {
    let Some(configured) = configured_external_gpu() else {
        tracing::warn!(
            "rinch: note_external_gpu_lost ignored: the app did not start with \
             App::external_gpu, and rinch watches its own device itself"
        );
        return;
    };
    tracing::error!("rinch: the app's GPU device was lost; frames wait for replace_external_gpu");
    GPU.note_external_lost(configured);
}
