//! How long the GPU drew the interface's own paints (#3894): what
//! [`paint_gpu_time()`] answers, and the timestamps it comes from.
//!
//! Vello records its passes into an encoder it submits itself, so rinch can
//! write no timestamp around them in one submission. A paint's renders are
//! therefore bracketed: a submission with one timestamp, Vello's, and one
//! with another. A timestamp is written once all that was submitted before it
//! has finished, so work already on the queue is not in the span. Work
//! submitted between the two would be: the submit gate tells when another
//! thread held a guard meanwhile ([`crate::gpu_submit::watch_others`]), and
//! such a paint is dropped.
//!
//! The answer comes back in a mapped buffer, by whichever poll or submission
//! is next. Nobody waits for it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::device_life::DeviceLife;
use crate::gpu_submit::{self, OthersWatch};

/// Whether the app asked for it: `App::measure_paint_gpu_time`.
static ON: AtomicBool = AtomicBool::new(false);

static NEWEST: Mutex<Newest> = Mutex::new(Newest {
    device: None,
    paints: 0,
    measured: None,
});

/// The renders of one paint that are timed apart: the slices of a split
/// frame, then the window's picture.
const SPANS: u32 = 2;
/// The paints whose times are on their way back. One more is not measured.
const IN_FLIGHT: usize = 4;
const BYTES: u64 = SPANS as u64 * 2 * wgpu::QUERY_SIZE as u64;

/// What [`paint_gpu_time()`] knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PaintGpuTime {
    /// Nothing is measured: the app did not ask
    /// ([`App::measure_paint_gpu_time`](crate::App::measure_paint_gpu_time)),
    /// the window is drawn by the software renderer or does not exist yet,
    /// or the GPU device has no `TIMESTAMP_QUERY`.
    NotAvailable,
    /// No paint has been measured on this device yet.
    Pending,
    /// The newest measurement there is.
    Measured {
        /// Which paint it was: the paints of all the app's windows are
        /// counted from 1. It is the same number until a newer paint has been
        /// measured, and skips the paints that were not.
        paint: u64,
        /// How long the GPU drew it. Never zero.
        time: Duration,
    },
}

/// How long the GPU took to draw the newest interface paint that was
/// measured, in any of the app's windows (issue #3894). An app that draws on
/// the GPU itself can tell by it whether a slow frame is its own work or the
/// interface's.
///
/// It is off until [`App::measure_paint_gpu_time`](crate::App::measure_paint_gpu_time)
/// turns it on. Call it from any thread; it never waits for the GPU.
///
/// - **What is timed** is the drawing of what a paint changed. Not in it:
///   compositing the picture with a viewport's textures and presenting it,
///   on whichever thread, copies of it, the app's own callbacks, and the
///   DevTools window. A redraw that changes nothing in the interface is no
///   paint.
/// - **Not every paint is measured.** One is left out when another thread
///   submitted to the queue while it was, since its time would hold that
///   work too. rinch knows of its own threads and of those that hold a
///   [`gpu_submit_guard`](crate::gpu_submit_guard) around their submissions:
///   work submitted without one can be in the time. So can the work of other
///   programs, and of another queue.
/// - **It comes a frame or more later,** when the GPU is done and rinch or
///   the app next submits or polls.
/// - After a lost device it is [`Pending`](PaintGpuTime::Pending) again.
///
/// ```ignore
/// if let PaintGpuTime::Measured { paint, time } = rinch::paint_gpu_time()
///     && paint != last_seen
/// {
///     last_seen = paint;
///     overlay.interface_ms = time.as_secs_f32() * 1000.0;
/// }
/// ```
pub fn paint_gpu_time() -> PaintGpuTime {
    if !is_on() || !crate::shell::renderer::gpu_presenting() {
        return PaintGpuTime::NotAvailable;
    }
    newest().answer()
}

pub(crate) fn set_on(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

fn is_on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// The features rinch asks its device for on top of the app's, where the
/// adapter has them.
pub(crate) fn wanted_features() -> wgpu::Features {
    if is_on() {
        wgpu::Features::TIMESTAMP_QUERY
    } else {
        wgpu::Features::empty()
    }
}

struct Newest {
    /// The device last painted on, and whether it can measure.
    device: Option<(DeviceLife, bool)>,
    paints: u64,
    measured: Option<(u64, Duration)>,
}

fn newest() -> MutexGuard<'static, Newest> {
    // Only plain values change under it.
    NEWEST.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Newest {
    fn answer(&self) -> PaintGpuTime {
        match (&self.device, self.measured) {
            (Some((life, _)), _) if life.is_lost() => PaintGpuTime::Pending,
            (Some((_, false)), _) => PaintGpuTime::NotAvailable,
            (_, Some((paint, time))) => PaintGpuTime::Measured { paint, time },
            _ => PaintGpuTime::Pending,
        }
    }

    /// A paint begins on the device of `life`. Its number.
    fn paint(&mut self, life: &DeviceLife, can: bool) -> u64 {
        if !self.is_on(life) {
            self.device = Some((life.clone(), can));
            self.measured = None;
        }
        self.paints += 1;
        self.paints
    }

    fn is_on(&self, life: &DeviceLife) -> bool {
        self.device.as_ref().is_some_and(|(of, _)| of.same(life))
    }

    fn note(&mut self, life: &DeviceLife, paint: u64, time: Duration) {
        let newer = self.measured.is_none_or(|(last, _)| last < paint);
        if newer && !time.is_zero() && self.is_on(life) {
            self.measured = Some((paint, time));
        }
    }
}

/// One renderer's measurements.
#[derive(Default)]
pub(crate) struct PaintTimer {
    slots: Vec<Arc<Slot>>,
    /// The paint being drawn.
    current: Option<Current>,
    /// The renders timed apart in the last paint that was measured.
    #[cfg(test)]
    pub(crate) last_spans: u32,
}

/// The queries of one paint, and the buffer their answers come back in.
struct Slot {
    queries: wgpu::QuerySet,
    resolved: wgpu::Buffer,
    mapped: wgpu::Buffer,
    /// From the paint's begin until its answer is read.
    busy: AtomicBool,
}

struct Current {
    paint: u64,
    /// `None`: it is not measured, or no longer.
    slot: Option<Arc<Slot>>,
    spans: u32,
    /// While a span is open.
    watch: Option<OthersWatch>,
}

impl PaintTimer {
    /// A render of this paint is about to be submitted. The first one begins
    /// the paint, which [`Self::finish`] or [`Self::cancel`] ends.
    pub(crate) fn open(&mut self, life: &DeviceLife, device: &wgpu::Device, queue: &wgpu::Queue) {
        if !is_on() || life.is_lost() {
            self.cancel();
            return;
        }
        if self.current.is_none() {
            let can = device.features().contains(wgpu::Features::TIMESTAMP_QUERY);
            let paint = newest().paint(life, can);
            self.current = Some(Current {
                paint,
                slot: can.then(|| self.free_slot(device)).flatten(),
                spans: 0,
                watch: None,
            });
        }
        let Some(current) = &mut self.current else {
            return;
        };
        debug_assert!(current.watch.is_none() && current.spans < SPANS);
        if let Some(slot) = &current.slot {
            current.watch = Some(gpu_submit::watch_others());
            slot.stamp(device, queue, current.spans * 2);
        }
    }

    /// The render has been submitted.
    pub(crate) fn close(&mut self, life: &DeviceLife, device: &wgpu::Device, queue: &wgpu::Queue) {
        let Some(current) = &mut self.current else {
            return;
        };
        let (Some(slot), Some(watch)) = (&current.slot, current.watch.take()) else {
            return;
        };
        if life.is_lost() {
            self.cancel();
            return;
        }
        slot.stamp(device, queue, current.spans * 2 + 1);
        current.spans += 1;
        if watch.saw_others() {
            slot.busy.store(false, Ordering::Release);
            current.slot = None;
        }
    }

    /// The paint's last render is closed: have its time come back.
    pub(crate) fn finish(&mut self, life: &DeviceLife, device: &wgpu::Device, queue: &wgpu::Queue) {
        let Some(current) = self.current.take() else {
            return;
        };
        let Some(slot) = current.slot else {
            return;
        };
        if life.is_lost() || current.spans == 0 {
            slot.busy.store(false, Ordering::Release);
            return;
        }
        #[cfg(test)]
        {
            self.last_spans = current.spans;
        }
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("rinch paint time"),
        });
        encoder.resolve_query_set(&slot.queries, 0..current.spans * 2, &slot.resolved, 0);
        encoder.copy_buffer_to_buffer(&slot.resolved, 0, &slot.mapped, 0, BYTES);
        gpu_submit::submit(queue, Some(encoder.finish()));

        let (life, paint) = (life.clone(), current.paint);
        let (spans, period) = (current.spans as usize, queue.get_timestamp_period());
        // It can submit the writes wgpu has yet to send (#3891).
        let _guard = gpu_submit::gpu_submit_guard();
        let answered = slot.clone();
        slot.mapped
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |mapped| {
                let time = mapped.is_ok().then(|| answered.read(spans, period));
                answered.busy.store(false, Ordering::Release);
                if let Some(time) = time {
                    newest().note(&life, paint, time);
                }
            });
    }

    /// The paint came to nothing.
    pub(crate) fn cancel(&mut self) {
        if let Some(slot) = self.current.take().and_then(|c| c.slot) {
            slot.busy.store(false, Ordering::Release);
        }
    }

    fn free_slot(&mut self, device: &wgpu::Device) -> Option<Arc<Slot>> {
        let free = self
            .slots
            .iter()
            .find(|s| !s.busy.load(Ordering::Acquire))
            .cloned();
        let slot = free.or_else(|| {
            (self.slots.len() < IN_FLIGHT).then(|| {
                let slot = Arc::new(Slot::new(device));
                self.slots.push(slot.clone());
                slot
            })
        })?;
        slot.busy.store(true, Ordering::Release);
        Some(slot)
    }
}

impl Slot {
    fn new(device: &wgpu::Device) -> Self {
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("rinch paint time"),
                size: BYTES,
                usage,
                mapped_at_creation: false,
            })
        };
        Self {
            queries: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("rinch paint time"),
                ty: wgpu::QueryType::Timestamp,
                count: SPANS * 2,
            }),
            resolved: buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
            mapped: buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST),
            busy: AtomicBool::new(false),
        }
    }

    /// Submit a timestamp of its own. An empty pass writes it: a device with
    /// `TIMESTAMP_QUERY` alone has them at passes only.
    fn stamp(&self, device: &wgpu::Device, queue: &wgpu::Queue, index: u32) {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("rinch paint time"),
        });
        encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("rinch paint time"),
            timestamp_writes: Some(wgpu::ComputePassTimestampWrites {
                query_set: &self.queries,
                beginning_of_pass_write_index: None,
                end_of_pass_write_index: Some(index),
            }),
        });
        gpu_submit::submit(queue, Some(encoder.finish()));
    }

    /// The time of the first `spans`, from the mapped buffer, which is given
    /// back.
    fn read(&self, spans: usize, period: f32) -> Duration {
        let stamps: Vec<u64> = {
            let Ok(view) = self.mapped.slice(..).get_mapped_range() else {
                return Duration::ZERO;
            };
            view.as_chunks::<8>()
                .0
                .iter()
                .map(|stamp| u64::from_le_bytes(*stamp))
                .collect()
        };
        self.mapped.unmap();
        span_time(&stamps[..spans * 2], period)
    }
}

/// The time between each pair of `stamps`, together. Zero when one is out of
/// order: a driver that does not answer truthfully is not believed.
fn span_time(stamps: &[u64], period: f32) -> Duration {
    let ticks = stamps
        .as_chunks::<2>()
        .0
        .iter()
        .try_fold(0u64, |sum, [begin, end]| {
            sum.checked_add(end.checked_sub(*begin)?)
        });
    Duration::from_nanos((ticks.unwrap_or(0) as f64 * f64::from(period)) as u64)
}

#[cfg(test)]
pub(crate) mod tests;
