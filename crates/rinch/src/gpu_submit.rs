//! Submitting to the shared device's queue and configuring a window's surface
//! from different threads (#3891).
//!
//! `wgpu::Surface::configure` waits for the queue to be empty, once. A
//! submission another thread makes during that wait leaves work in flight at
//! its end, which wgpu 30 reports as a validation error (`GpuWaitTimeout`):
//! by default a panic. So every configure in rinch is `configure` here, and
//! it does two things:
//!
//! - It holds the process's gate (`gate.rs`) alone, which waits for every
//!   [`GpuSubmitGuard`] and keeps new ones out. With each thread's submits
//!   (and the calls that flush pending writes) under a guard the error does
//!   not happen.
//! - Submits made without a guard can still cause it. wgpu then has changed
//!   nothing (the surface keeps the swapchain it had, or none), so it is
//!   configured again, for a bounded time: a thread that always has work in
//!   flight never leaves the queue empty. After that the caller is told
//!   (`false`), must not acquire a frame, and configures at a later one.
//!
//! A failed configure also drops, uncalled, the callbacks (`map_async`,
//! `on_submitted_work_done`) of the work that finished during its wait. Vello
//! would wait for its own for good, so `call_finished` has them called
//! before each try, however far behind the GPU is (#3901).
//!
//! In the browser wgpu's configure waits for nothing and cannot fail this
//! way, and the page's main thread may not block: there is no gate there, and
//! a guard does nothing.
//!
//! A test (`gpu_submit/tests.rs`) fails when a configure or a submit is
//! written past this module.

use std::marker::PhantomData;

#[cfg(all(
    test,
    not(target_arch = "wasm32"),
    any(feature = "gpu-renderer", feature = "android-gpu")
))]
mod backlog_tests;
#[cfg(not(target_arch = "wasm32"))]
mod gate;
#[cfg(all(test, feature = "gpu-renderer", target_os = "linux"))]
mod surface_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

#[cfg(not(target_arch = "wasm32"))]
use gate::Gate;

/// One gate for the process, not one for each device: a thread can take it
/// before rinch has published a device, and across a device's replacement.
#[cfg(not(target_arch = "wasm32"))]
static GATE: Gate = Gate::new();

/// Held around a thread's own submissions to the device it shares with rinch:
/// see [`gpu_submit_guard`].
#[must_use = "the guard is given back when it is dropped"]
pub struct GpuSubmitGuard {
    #[cfg(not(target_arch = "wasm32"))]
    _hold: gate::Hold<'static>,
    /// It belongs to the thread that took it.
    _not_send: PhantomData<*const ()>,
}

impl std::fmt::Debug for GpuSubmitGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("GpuSubmitGuard")
    }
}

/// Keep rinch from configuring a window's surface while this thread submits
/// to the wgpu queue it shares with rinch (issue #3891).
///
/// An app that submits from a thread of its own takes the guard around each
/// `queue.submit`, and drops it right after:
///
/// ```ignore
/// std::thread::spawn(move || loop {
///     let commands = record(&gpu.device);
///     let guard = rinch::gpu_submit_guard();
///     gpu.queue.submit([commands]);
///     drop(guard);
///     registrar.notify_frame_ready();
/// });
/// ```
///
/// wgpu configures a surface (when a window opens, is resized, or changes its
/// vsync) only while the queue is empty, and fails when another thread
/// submits meanwhile. Without the guard rinch tries again, but a thread that
/// always has work in flight can keep it from ever succeeding, and the window
/// then shows its last frame until the thread pauses. wgpu can also lose the
/// `map_async` and `on_submitted_work_done` callbacks of unguarded work.
///
/// - **`Queue::on_submitted_work_done` and `Buffer::map_async`** can submit
///   too (writes wgpu has yet to send): call them under the guard as well.
/// - **Any number of threads** hold a guard at once; they do not wait for
///   each other. A thread that holds one can take another.
/// - **It waits** only while a surface is being configured, which includes
///   the GPU finishing what it was given: so call it on a render thread
///   rather than the interface thread. The wait is limited (a second), so
///   that no mistake in its use can lock up the app for good.
/// - **Keep it short.** rinch waits for the guards before it configures, up
///   to a quarter of a second, and then goes ahead as if there were none. Do
///   not hold one while waiting for the interface thread or for another
///   thread that submits, nor take one while holding a mutex that a wgpu
///   callback locks: rinch may be running that callback.
/// - **Inside rinch's own callbacks** (a surface's GPU render callback,
///   `on_frame_composited`) none is needed. Taking one there is allowed, and
///   so is taking one in a callback wgpu runs.
/// - **It is not a lock on the queue:** wgpu's queue already takes
///   submissions from several threads.
///
/// **On the web** the guard does nothing and never waits, so the same code
/// runs there, on the page's main thread too: a browser configures a canvas
/// without waiting for the queue.
pub fn gpu_submit_guard() -> GpuSubmitGuard {
    GpuSubmitGuard {
        #[cfg(not(target_arch = "wasm32"))]
        _hold: GATE.enter(),
        _not_send: PhantomData,
    }
}

/// Note whether another thread may submit to the queue, for what this thread
/// submits meanwhile to be timed ([`crate::paint_gpu_time()`]).
#[cfg(feature = "gpu-renderer")]
pub(crate) fn watch_others() -> OthersWatch {
    GATE.watch()
}

#[cfg(feature = "gpu-renderer")]
pub(crate) type OthersWatch = gate::Watch<'static>;

/// rinch's own `queue.submit`, under a guard: a window may be configured on
/// another thread.
pub(crate) fn submit<I: IntoIterator<Item = wgpu::CommandBuffer>>(
    queue: &wgpu::Queue,
    commands: I,
) -> wgpu::SubmissionIndex {
    let _guard = gpu_submit_guard();
    queue.submit(commands)
}

/// Configure a canvas's surface: the browser waits for nothing.
#[cfg(web_gpu)]
pub(crate) fn configure_canvas(
    surface: &wgpu::Surface<'_>,
    device: &wgpu::Device,
    config: &wgpu::SurfaceConfiguration,
) {
    surface.configure(device, config);
}

#[cfg(all(
    not(target_arch = "wasm32"),
    any(feature = "gpu-renderer", feature = "android-gpu")
))]
pub(crate) use configuring::configure;

#[cfg(all(
    not(target_arch = "wasm32"),
    any(feature = "gpu-renderer", feature = "android-gpu")
))]
mod configuring {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use wgpu::wgc::present::ConfigureSurfaceError;
    use wgpu::{Device, Queue, Surface, SurfaceConfiguration};

    use super::GATE;
    use crate::device_life::DeviceLife;

    /// How long one [`configure`] tries again while other threads submit
    /// without a guard. The window's thread waits meanwhile.
    const RETRY_FOR: Duration = Duration::from_millis(20);

    /// Past this, [`configure`] has waited for the GPU long enough: it does
    /// not begin another wait for what unguarded threads gave it meanwhile.
    const WAITED_LONG: Duration = Duration::from_millis(250);

    /// How often a wait for the GPU asks anew: see [`call_finished`].
    const ASK_AGAIN_EVERY: Duration = Duration::from_millis(5);

    /// The last resort against a wait without an end: a GPU that hangs and a
    /// driver that does not say so, or a wgpu that keeps a callback. Longer
    /// than drivers take to reset a hung GPU (Windows 2 s, Linux about 10).
    const GIVE_UP: Duration = Duration::from_secs(30);

    /// Configure `surface` for `config` on `device`, whose life and queue
    /// these are, while no guarded thread submits. Any error but the one
    /// below is reported as `Surface::configure` reports it (an error scope
    /// of the caller's, or the device's error handler).
    ///
    /// It waits for the GPU to finish what it was given, as wgpu's own
    /// configure does. It looks every 2 ms or more often, so it can end that
    /// much later, and can miss a shorter gap between two unguarded submissions.
    ///
    /// `false`: other threads kept the queue busy without a guard, or lost
    /// this one's callback with a failing configure of their own and no
    /// answer followed, or the GPU did not finish in [`GIVE_UP`]. The surface is as it was, not at
    /// `config`, so no frame may be acquired from it until a later call
    /// answers `true`.
    #[must_use = "an unconfigured surface must not be asked for a frame"]
    pub(crate) fn configure(
        life: &DeviceLife,
        surface: &Surface<'_>,
        device: &Device,
        queue: &Queue,
        config: &SurfaceConfiguration,
    ) -> bool {
        let _alone = GATE.configure();
        configure_behind(&WgpuQueue {
            life,
            surface,
            device,
            queue,
            config,
        })
    }

    /// Say, once a process, that other threads are why a window waits.
    fn warn_queue_busy() {
        static WARNED: AtomicBool = AtomicBool::new(false);
        if !WARNED.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                "a window's surface cannot be configured while another thread keeps \
                 submitting to the shared GPU queue, or configuring a surface on it; \
                 its frames wait. Hold rinch::gpu_submit_guard() around those calls"
            );
        }
    }

    /// What [`configure_behind`] asks of wgpu, so that a test can stand in
    /// for a GPU that is far behind (`backlog_tests.rs`).
    pub(super) trait Backlog {
        /// Have `call` called once the work given to the GPU so far is done.
        /// Another thread's failing configure may drop it uncalled instead.
        fn when_done(&self, call: Box<dyn FnOnce() + Send>);
        /// Have the callbacks of finished work called.
        fn call_back(&self);
        /// Whether the device is known to be lost.
        fn is_lost(&self) -> bool;
        /// [`device_is_gone`].
        fn is_gone(&self) -> bool;
        /// [`configured`].
        fn configured(&self) -> bool;
    }

    struct WgpuQueue<'a> {
        life: &'a DeviceLife,
        surface: &'a Surface<'a>,
        device: &'a Device,
        queue: &'a Queue,
        config: &'a SurfaceConfiguration,
    }

    impl Backlog for WgpuQueue<'_> {
        fn when_done(&self, call: Box<dyn FnOnce() + Send>) {
            self.queue.on_submitted_work_done(call);
        }

        /// Not with `Device::poll`, which panics when it is the first to
        /// learn that the device is lost: a submission also calls them, and
        /// tells the device-lost callback instead.
        fn call_back(&self) {
            self.queue.submit([]);
        }

        fn is_lost(&self) -> bool {
            self.life.is_lost()
        }

        fn is_gone(&self) -> bool {
            device_is_gone(self.device)
        }

        fn configured(&self) -> bool {
            configured(self.surface, self.device, self.config)
        }
    }

    /// [`configure`], once no guarded thread submits.
    pub(super) fn configure_behind(gpu: &impl Backlog) -> bool {
        let start = Instant::now();
        loop {
            if !call_finished(gpu, GIVE_UP) {
                if start.elapsed() >= GIVE_UP {
                    tracing::error!(
                        "the GPU has not finished its work in {GIVE_UP:?}; a window's \
                         surface is not configured, and its frames wait"
                    );
                } else {
                    warn_queue_busy();
                }
                return false;
            }
            // After a long wait, only if that emptied the queue: wgpu would
            // wait as long again for work given meanwhile, and then fail.
            let idle = start.elapsed() < WAITED_LONG || call_finished(gpu, RETRY_FOR);
            if idle && gpu.configured() {
                return true;
            }
            if start.elapsed() >= RETRY_FOR {
                warn_queue_busy();
                return false;
            }
        }
    }

    /// `surface.configure`; `false` when submissions made meanwhile failed it.
    pub(super) fn configured(
        surface: &Surface<'_>,
        device: &Device,
        config: &SurfaceConfiguration,
    ) -> bool {
        // Error scopes are per thread: this takes no other thread's errors.
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        surface.configure(device, config);
        match pollster::block_on(scope.pop()) {
            None => true,
            Some(e) if queue_was_busy(&e) => false,
            Some(_) => {
                // Not about other threads: try once more, now reporting to
                // whoever would have heard of it.
                surface.configure(device, config);
                true
            }
        }
    }

    /// Whether `error` is wgpu's "work was submitted while I waited".
    fn queue_was_busy(error: &wgpu::Error) -> bool {
        let mut cause: Option<&(dyn std::error::Error + 'static)> = match error {
            wgpu::Error::Validation { source, .. } => Some(&**source),
            _ => None,
        };
        while let Some(e) = cause {
            if let Some(e) = e.downcast_ref::<ConfigureSurfaceError>() {
                return matches!(e, ConfigureSurfaceError::GpuWaitTimeout);
            }
            cause = e.source();
        }
        false
    }

    /// What became of the callbacks one [`call_finished`] gave to wgpu.
    #[derive(Default)]
    struct Answers {
        called: AtomicBool,
        dropped: AtomicBool,
    }

    /// Such a callback: it also tells when it is dropped uncalled.
    struct Ask(Arc<Answers>);

    impl Ask {
        fn answer(self) {
            self.0.called.store(true, Ordering::Release);
        }
    }

    impl Drop for Ask {
        fn drop(&mut self) {
            self.0.dropped.store(true, Ordering::Release);
        }
    }

    /// Wait for the work given to the GPU so far and have wgpu call its
    /// callbacks. `false`: that was not seen within `limit`. On a lost
    /// device there is nothing to wait for (`true`).
    ///
    /// It gives wgpu a callback of its own, but another thread that polls,
    /// submits or configures may take that one, with all others that are due:
    ///
    /// - A configure that then fails drops them. That is no promise that the
    ///   work was finished, so this asks again. From the first such drop it
    ///   waits [`WAITED_LONG`] for an answer, whether or not another drop
    ///   follows, and then gives up (`false`).
    /// - A poll calls them in turn, and one before ours may take its time, or
    ///   wait for this very thread. So this also asks anew every
    ///   [`ASK_AGAIN_EVERY`]. wgpu hands out callbacks in the order of their
    ///   work: any answer says that the earlier ones are out of its hands,
    ///   where a failing configure can no longer lose them.
    fn call_finished(gpu: &impl Backlog, limit: Duration) -> bool {
        if gpu.is_lost() {
            return true;
        }
        let answers = Arc::new(Answers::default());
        let ask = || {
            let ask = Ask(answers.clone());
            gpu.when_done(Box::new(move || ask.answer()));
        };
        ask();
        let start = Instant::now();
        let mut ask_again = ASK_AGAIN_EVERY;
        let mut first_dropped = None;
        loop {
            gpu.call_back();
            // `dropped` first: an answered one is dropped too, after that.
            let dropped = answers.dropped.swap(false, Ordering::AcqRel);
            if answers.called.load(Ordering::Acquire) || gpu.is_lost() {
                return true;
            }
            let waited = start.elapsed();
            if waited >= limit {
                return false;
            }
            if dropped {
                first_dropped.get_or_insert(waited);
            }
            if first_dropped.is_some_and(|at| waited - at >= WAITED_LONG) {
                return false;
            }
            if waited >= ask_again {
                if gpu.is_gone() {
                    return true;
                }
                ask_again = waited + ASK_AGAIN_EVERY;
                ask();
            } else if dropped {
                ask();
            }
            // Each turn is a submission too: fewer of them in a long wait.
            std::thread::sleep(
                (waited / 20).clamp(Duration::from_micros(100), Duration::from_millis(2)),
            );
        }
    }

    /// Whether `device` was lost or destroyed, also when nobody told its life
    /// (an app's own device): it then calls nothing back any more.
    ///
    /// wgpu has no call that asks. But it refuses to map a buffer of such a
    /// device at once, inside `map_async`, and otherwise answers no earlier
    /// than the next submission or poll. The buffer is a new one each time:
    /// unmapping one to use it again would race with another thread's poll.
    pub(super) fn device_is_gone(device: &Device) -> bool {
        // A buffer made on a lost device is an invalid one, and using that is
        // a validation error; having no memory for it says nothing.
        let no_memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let invalid = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("rinch: is the device there"),
            size: 4,
            usage: wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let refused = Arc::new(AtomicBool::new(false));
        let seen = refused.clone();
        buffer.map_async(wgpu::MapMode::Read, .., move |mapped| {
            seen.store(mapped.is_err(), Ordering::Release);
        });
        let refused = refused.load(Ordering::Acquire);
        drop(pollster::block_on(invalid.pop()));
        pollster::block_on(no_memory.pop()).is_none() && refused
    }
}
