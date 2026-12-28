//! Whether a GPU device is known to be lost, and the one way to poll it.
//!
//! wgpu's `Device::poll` does not return a "device lost" error from the
//! driver, it panics (Vulkan's fence query can answer with one). So a device
//! known to be lost must never be polled again. Vello polls too: in
//! `Renderer::check_frames`, and at the start of `Renderer::render_to_texture`,
//! when an earlier frame's counters are still on their way back.
//!
//! Every device rinch draws on has one [`DeviceLife`], shared by whoever
//! learns of the loss (the device-lost callback, or the app that owns the
//! device) and everyone that draws on the device (the published `GpuHandle`,
//! each window's renderer, shown, parked or not published yet, and on Android
//! the `GpuContext` and its window's surface). Every poll of the desktop
//! shell, the Android shell and the embed overlay, and every Vello call that
//! polls, is one of the methods here, which do nothing on a lost device. A
//! test (`device_life_tests.rs`) fails when one is written anywhere else.
//!
//! A loss that a poll is the *first* to report still panics inside wgpu:
//! nothing says so beforehand.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use vello::{FrameCheck, RenderParams, Renderer, Scene};
use wgpu::{Device, PollError, PollStatus, PollType, Queue, TextureView};

/// Whether one device is known to be lost. A clone speaks of the same device.
/// Once lost, a device stays lost: its replacement has a life of its own.
#[derive(Clone, Debug, Default)]
pub(crate) struct DeviceLife(Arc<AtomicBool>);

impl DeviceLife {
    /// The device was lost: it is not polled from now on.
    // The embed overlay's host owns its device and does not tell rinch.
    #[cfg_attr(
        not(any(feature = "gpu-renderer", feature = "android-gpu")),
        allow(dead_code)
    )]
    pub(crate) fn note_lost(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub(crate) fn is_lost(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }

    /// Whether both are of one device.
    #[cfg(feature = "gpu-renderer")]
    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Poll `device`, whose life this is; `None`, and no poll, when it is
    /// lost. What the caller waits for may then never come: it must not go on
    /// to block on a callback.
    pub(crate) fn poll(
        &self,
        device: &Device,
        poll: PollType,
    ) -> Option<Result<PollStatus, PollError>> {
        (!self.is_lost()).then(|| device.poll(poll))
    }

    /// `Renderer::check_frames`. The frames still out on a lost device never
    /// come back, so nothing is pending there; what replaces the device draws
    /// every window again.
    pub(crate) fn check_frames(&self, renderer: &mut Renderer, device: &Device) -> FrameCheck {
        if self.is_lost() {
            return FrameCheck::Settled;
        }
        renderer.check_frames(device)
    }

    /// `Renderer::render_to_texture`; an error, and nothing drawn, when the
    /// device is lost.
    pub(crate) fn render(
        &self,
        renderer: &mut Renderer,
        device: &Device,
        queue: &Queue,
        scene: &Scene,
        target: &TextureView,
        params: &RenderParams,
    ) -> Result<(), String> {
        if self.is_lost() {
            return Err("the GPU device is lost".into());
        }
        // Vello submits in there.
        let _guard = crate::gpu_submit::gpu_submit_guard();
        renderer
            .render_to_texture(device, queue, scene, target, params)
            .map_err(|e| format!("render_to_texture failed: {e:?}"))
    }
}

#[cfg(test)]
#[path = "device_life_tests.rs"]
mod tests;

/// The crate's own source files under `dir`, tests left out, for the tests
/// that no call goes past a module.
#[cfg(test)]
pub(crate) fn sources(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        // Test code owns its devices.
        let test = name == "tests"
            || ["_test.rs", "_tests.rs", "_tests", "_oracle.rs"]
                .iter()
                .any(|end| name.ends_with(end));
        if test || name == "tests.rs" {
            continue;
        }
        if path.is_dir() {
            sources(&path, found);
        } else if name.ends_with(".rs") {
            found.push(path);
        }
    }
}

/// Watching the polls of a device whose loss a test only pretends (a real
/// driver fault cannot be asked for): wgpu runs an idle queue's
/// `on_submitted_work_done` callbacks at the next poll or submission.
#[cfg(all(test, feature = "gpu-renderer"))]
pub(crate) mod probe {
    use super::*;

    /// Have the GPU finish everything, the writes wgpu has yet to submit
    /// included: a callback registered then waits for no work, only for the
    /// next poll.
    fn idle(device: &Device, queue: &Queue) {
        crate::gpu_submit::submit(queue, []);
        device.poll(PollType::wait_indefinitely()).unwrap();
    }

    /// Whether the device is polled, or submitted to, from now on.
    pub(crate) fn polled(device: &Device, queue: &Queue) -> Arc<AtomicBool> {
        idle(device, queue);
        let polled = Arc::new(AtomicBool::new(false));
        let seen = polled.clone();
        queue.on_submitted_work_done(move || seen.store(true, Ordering::SeqCst));
        polled
    }

    /// Mark `life` lost at the `n`th poll or submission from now, as a driver
    /// that fails in it does. The answer is whether another came after it.
    pub(crate) fn lose_at(
        n: usize,
        device: &Device,
        queue: &Queue,
        life: &DeviceLife,
    ) -> Arc<AtomicBool> {
        idle(device, queue);
        let after = Arc::new(AtomicBool::new(false));
        arm(n, queue.clone(), life.clone(), after.clone());
        after
    }

    fn arm(n: usize, queue: Queue, life: DeviceLife, after: Arc<AtomicBool>) {
        let next = queue.clone();
        queue.on_submitted_work_done(move || match n {
            0 => after.store(true, Ordering::SeqCst),
            _ => {
                if n == 1 {
                    life.note_lost();
                }
                arm(n - 1, next, life, after);
            }
        });
    }
}
